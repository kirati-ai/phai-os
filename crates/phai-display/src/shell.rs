//! What the desktop draws around the programs (desktop/docs/plan.md stages 2 and 6), in Phai's
//! water-drop glass on green-black, small and tidy as the owner asked (2026-12-02: "เล็กๆ compact",
//! "เมนูบาร์ด้านบน และ taskbar อยู่ตรงกลางด้านล่างเหมือนๆ osx"): a thin menu bar along the top (the
//! bamboo mark that opens the menu, the program in front, the language, Thai time), a dock in the
//! middle of the bottom (the programs, then the open windows), window frames with a low title bar
//! and three small lights on the left, the menu that searches in Thai, a toast, the pointer. Every
//! place a click can land is named here too, so drawing and input agree.
//!
//! Made by hand for now: decision 41 puts every Desktop screen in Phai Studio; these move to
//! `.phf` forms when phai-ui can draw on Phai Desktop (phai-studio/docs/requests.md, item 5).

use crate::canvas::{over, Canvas, Rect};
use phai_font::shape::{layout, Cache, Placed};
use std::collections::HashMap;
use phai_font::Font;

/// The text size the person chose (แผงควบคุม > หน้าตา > ขนาดตัวอักษร, as the Mac's Text size), in
/// pixels at 100 %: 11 to 24; 13 is Phai's own (the owner, 2026-12-06: "มันควรจะมี font size ด้วย
/// เหมือน mac"). Every word Phai draws is that much larger (`text`, `Look::width`), and what holds
/// words grows with it (`tx`): the menu bar, title bars, menus, การตั้งค่าด่วน.
static TEXT_PX: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(TEXT_DEFAULT);
pub const TEXT_DEFAULT: i32 = 13;
pub const TEXT_SIZES: std::ops::RangeInclusive<i32> = 11..=24;

pub fn set_text_px(px: i32) {
    TEXT_PX.store(px.clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end()), std::sync::atomic::Ordering::Relaxed);
}

pub fn text_px() -> i32 {
    TEXT_PX.load(std::sync::atomic::Ordering::Relaxed)
}

/// How much larger words are than Phai's own size (1 while [`words_at_own_size`] draws).
pub fn text_k() -> f32 {
    if AT_OWN_SIZE.with(|a| a.get()) {
        return 1.0;
    }
    text_px() as f32 / TEXT_DEFAULT as f32
}

thread_local! {
    static AT_OWN_SIZE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f` with words drawn and measured at Phai's own size: for a form drawn as large as the words
/// through phai-surface's Scaled (การตั้งค่าด่วน), which grows its words with everything else; they
/// are not grown a second time. As it was after, even if `f` panics.
pub fn words_at_own_size<R>(f: impl FnOnce() -> R) -> R {
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            AT_OWN_SIZE.with(|a| a.set(self.0));
        }
    }
    let _back = Back(AT_OWN_SIZE.with(|a| a.replace(true)));
    f()
}

/// A size that holds words, grown with them (never smaller than it is at Phai's own size).
pub fn tx(v: i32) -> i32 {
    ((v as f32 * text_k()).round() as i32).max(v * *TEXT_SIZES.start() / TEXT_DEFAULT)
}

pub fn menubar_h() -> i32 {
    tx(28)
}

pub fn title_h() -> i32 {
    tx(28)
}

pub const FRAME_R: f32 = 10.0;
pub const DOCK_H: i32 = 58;
pub const DOCK_GAP: i32 = 8;
/// The room the dock keeps at the bottom.
pub const BOTTOM: i32 = DOCK_H + 2 * DOCK_GAP;

pub const TEXT: (u8, u8, u8) = (232, 255, 243);
/// The menu bar's line and the menus' edges: one solid colour, the same over any ground (the owner,
/// 2026-12-06: "สีเส้นขอบ ให้เหมือนกันเลย ไม่ต้องไล่สี").
pub const EDGE: u32 = 0xFF2E_5C46;
pub const DIM: (u8, u8, u8) = (150, 205, 175);
pub const EMERALD: (u8, u8, u8) = (52, 211, 153);

/// A program the menu starts.
pub struct App {
    pub th: &'static str,
    pub en: &'static str,
    pub cmd: &'static str,
    pub icon: &'static str,
}

impl App {
    /// The name people read on a short place (a tile in the program panel, a window's tab): the Thai name, or the
    /// English one when the desktop is in English (`language = en`).
    pub fn name(&self) -> &'static str {
        if phai_surface::words::language() == "en" {
            self.en
        } else {
            self.th
        }
    }

    /// The whole name, Thai first then English (the owner, 2026-12-10: "ไฟล์ไผ่ · Phai Files";
    /// docs/programs.md), for the dock and the bar; the English alone when the desktop is in English.
    pub fn full(&self) -> String {
        if phai_surface::words::language() == "en" || self.th == self.en {
            self.en.to_string()
        } else {
            format!("{} · {}", self.th, self.en)
        }
    }
}

/// The dock's main programs, the first of APPS: โปรแกรม, ตั้งค่าไผ่ and ไฟล์ไผ่ (the owner, 2026-12-14:
/// "3 ตัวนี้ คือโปรแกรมหลัก"); after them come the programs the person installed, and the program
/// panel finds them all.
pub const DOCK_APPS: usize = 3;

/// Phai Server's own desktop (blueprint 7.1 decision 42): set once at start from /etc/phai-release.
static SERVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The machine's version of Phai OS, as /etc/phai-release says it now (an update changes it under a running
/// desktop); on another computer, this build's.
pub fn version() -> String {
    let release = std::fs::read_to_string("/etc/phai-release").ok();
    release.map(|r| phai_sys::parse_release(Some(&r), "").version).filter(|v| !v.is_empty()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").into())
}

/// The version as people read it: [`version`] and the release's stage, Thai first ("1.0.0 รุ่นทดลอง · Preview").
pub fn version_shown() -> String {
    let release = std::fs::read_to_string("/etc/phai-release").ok();
    match phai_sys::stage_words(release.as_deref()) {
        Some(w) => format!("{} {w}", version()),
        None => version(),
    }
}

/// Where a maximized window's content goes on a `w` x `h` screen: the whole width, from under the
/// menu bar and its own title bar down to the top of the dock (the owner, 2026-12-06: a maximized
/// window "ไม่เต็มหน้าจอ", then "ด้านล่างมันต้องถึงแค่ ด้านบน ของ กลุ่ม icon").
///
/// When the dock hides for a maximized window (the setting, on by default: the owner, 2026-12-21: "ถ้าเปิด
/// window maximized ให้ซ่อน dock ด้านล่าง"), the window goes down to the screen's bottom instead
/// ([`maximized_in`]). The menu bar hides with it (2026-12-28), so the window's title bar is at the screen's top.
pub fn maximized(w: i32, h: i32) -> Rect {
    maximized_in(w, h, dock_hides())
}

/// Where the installer from the CD stands while installing (the owner, 2026-12-21: "ตอนติดตั้ง ควรเอาปุ่ม close
/// หน้าต่างออก"): the whole screen `w` x `h` under the menu bar, no frame; its page drawn in the middle (setup.rs).
pub fn installing_area(w: i32, h: i32) -> Rect {
    let top = menubar_h().min(h.max(0));
    Rect::new(0, top, w.max(0), (h - top).max(0))
}

/// [`maximized`] with the dock hiding for it (`to_bottom`: down to the screen's bottom) or not (down
/// to the dock's top).
pub fn maximized_in(w: i32, h: i32, to_bottom: bool) -> Rect {
    // the menu bar hides with the dock
    let top = if to_bottom { title_h() } else { menubar_h() + title_h() };
    let bottom = if to_bottom { h } else { h - DOCK_GAP - DOCK_H };
    Rect::new(0, top, w, bottom - top)
}

/// The area between the menu bar and the dock's top: snapped windows' zones stay above the dock,
/// which shows while no window is maximized.
pub fn work_area(w: i32, h: i32) -> Rect {
    maximized_in(w, h, false)
}

/// The dock hides while the window in front is maximized (`dock_hide` in desktop.conf, on by default).
static DOCK_HIDES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_dock_hides(on: bool) {
    DOCK_HIDES.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn dock_hides() -> bool {
    DOCK_HIDES.load(std::sync::atomic::Ordering::Relaxed)
}

/// How long every window's move on the screen lasts, in one place (the owner, 2026-12-21: "ให้ไหลเร็วกว่านี้
/// เอาสักครึ่งวิ"): opening, closing, minimizing (fading where it stands, or pouring into the dock), maximizing
/// and restoring, and the dock's slide that goes with maximizing. Menus may fade quicker.
pub const WINDOW_MS: u64 = 500;

/// A window's move on the screen ([`anim_ms`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anim {
    /// Fading in or out where it stands (opening, closing, minimizing).
    Fade,
    /// Pouring into or out of its dock tile (the genie, chosen in ตั้งค่า).
    Genie,
    /// From its old place and size to its new one (maximize, restore, full screen and back).
    Morph,
    /// The dock sliding down out of sight or back up.
    DockSlide,
}

/// Windows move on the screen (`motion = off` in desktop.conf: nothing moves, everything is at once).
static MOTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_motion(on: bool) {
    MOTION.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn motion() -> bool {
    MOTION.load(std::sync::atomic::Ordering::Relaxed)
}

/// How long `a` lasts now, in milliseconds: 0 when motion is off.
pub fn anim_ms(a: Anim) -> u64 {
    anim_ms_with(a, motion())
}

/// [`anim_ms`] with motion on or off.
pub fn anim_ms_with(a: Anim, motion: bool) -> u64 {
    if !motion {
        return 0;
    }
    match a {
        Anim::Fade | Anim::Genie | Anim::Morph | Anim::DockSlide => WINDOW_MS,
    }
}

/// Where a window stands at step `t` (0 to 1) of moving from `from` to `to` (maximize, restore):
/// eased at both ends.
pub fn morph_rect(from: Rect, to: Rect, t: f32) -> Rect {
    let t = t.clamp(0.0, 1.0);
    let k = t * t * (3.0 - 2.0 * t);
    let l = |a: i32, b: i32| a + ((b - a) as f32 * k).round() as i32;
    Rect::new(l(from.x, to.x), l(from.y, to.y), l(from.w, to.w).max(1), l(from.h, to.h).max(1))
}

/// The size and the xdg_toplevel states (1 maximized, 2 full screen, 4 activated) a window is told when
/// the keyboard comes to it or goes. A maximized one stays so without the keyboard: told 0 x 0 and no
/// state (until 2026-12-19) it shrank to its own size and stayed shrunk (the owner's Dell: "maximize
/// ไม่เต็มจอ"). 0 x 0: the program keeps its own size.
pub fn told(screen: (i32, i32), full: bool, max: bool, snapped: Option<(i32, i32)>, active: bool) -> (i32, i32, Vec<u32>) {
    let (w, h, mut states) = if full {
        (screen.0, screen.1, vec![2])
    } else if max {
        let m = maximized(screen.0, screen.1);
        (m.w, m.h, vec![1])
    } else {
        let (w, h) = snapped.unwrap_or((0, 0));
        (w, h, vec![])
    };
    if active {
        states.push(4);
    }
    (w, h, states)
}

/// The terminal at the desktop's text size (foot's own default is 8 points), its fonts by name: "monospace"
/// is answered with a Thai font of uneven widths when LANG=th, and foot warns of it in its window. Any
/// other program is left as it is.
pub fn terminal_font(argv: &mut Vec<String>, k: f32) {
    if argv.first().is_some_and(|p| p == "foot") {
        // the terminal alone is called by its name, not "foot" (a program in it names its own window)
        if let (1, Some(i)) = (argv.len(), app_index("foot")) {
            argv.extend(["-T".to_string(), apps()[i].full()]);
        }
        let n = (8.0 * k).round();
        argv.splice(1..1, ["-o".to_string(), format!("main.font=Noto Sans Mono:size={n}, Noto Sans Thai:size={n}")]);
    }
}

/// The administrator's terminal under its own name: in its title bar, the top bar and the dock (it was
/// "foot" with a letter f on Phai Server, 2026-12-19). What runs in it cannot name it otherwise.
pub fn admin_terminal() -> Vec<String> {
    let name = app_index("admin-terminal").map(|i| apps()[i].full()).unwrap_or_default();
    ["foot", "-a", "admin-terminal", "-T", &name, "-o", "locked-title=yes"].map(String::from).to_vec()
}

#[cfg(test)]
mod told_tests {
    use super::*;

    #[test]
    fn a_moved_window_is_not_shown_with_its_old_picture() {
        let (was, wanted) = ((800, 600), (1366, 736));
        assert!(!morph_arrived(Some(was), was, wanted, 0) && !morph_arrived(Some(was), was, wanted, MORPH_WAIT_MS - 1));
        assert!(morph_arrived(Some(wanted), was, wanted, 0));
        assert!(morph_arrived(Some((1360, 720)), was, wanted, 0), "whole letters only");
        assert!(morph_arrived(None, was, wanted, 0), "gone");
        assert!(morph_arrived(Some(was), was, was, 0), "nothing to wait for");
        assert!(morph_arrived(Some(was), was, wanted, MORPH_WAIT_MS), "a program that never answers");
    }

    /// A window on its way is told one size after another, each nearer, and then its last.
    #[test]
    fn a_window_is_told_each_size_on_its_way() {
        for (from, to) in [(Rect::new(300, 200, 800, 500), Rect::new(0, 0, 2048, 1152)), (Rect::new(0, 0, 2048, 1152), Rect::new(300, 200, 800, 500))] {
            for late in [0.0, 30.0, 150.0] {
                let sizes: Vec<_> = (0..50).map(|k| next_size(from, to, k as f32 * 10.0, late, 500.0)).collect();
                let told: Vec<_> = sizes.iter().flatten().collect();
                assert!(told.len() > 20 && sizes.last() == Some(&None), "{late}");
                let far = |s: &(i32, i32)| (s.0 - to.w).abs() + (s.1 - to.h).abs();
                assert!(told.windows(2).all(|w| far(w[1]) <= far(w[0])), "{late}: never away from where it goes");
            }
            assert_eq!(next_size(from, to, 0.0, 900.0, 500.0), None, "a slow one: its last size at once");
            assert_eq!(next_size(from, from, 0.0, 0.0, 500.0), None, "nowhere to go");
        }
    }

    #[test]
    fn a_maximized_window_stays_so_without_the_keyboard() {
        let m = maximized(1366, 768);
        assert_eq!(told((1366, 768), false, true, None, true), (m.w, m.h, vec![1, 4]));
        assert_eq!(told((1366, 768), false, true, None, false), (m.w, m.h, vec![1]));
        assert_eq!(told((1366, 768), true, true, None, false), (1366, 768, vec![2]));
        assert_eq!(told((1366, 768), false, false, Some((683, 600)), false), (683, 600, vec![]));
        assert_eq!(told((1366, 768), false, false, None, false), (0, 0, vec![]));
    }

    #[test]
    fn the_admin_terminal_is_called_by_its_name() {
        let argv = admin_terminal();
        assert_eq!(argv[4], "เทอร์มินัลผู้ดูแล · Admin terminal");
        assert_eq!(owner(&argv[2], ""), Owner::App(app_index("admin-terminal").unwrap()));
    }

    #[test]
    fn the_terminals_font_is_named() {
        let mut a: Vec<String> = ["foot", "htop"].map(String::from).to_vec();
        terminal_font(&mut a, 1.25);
        assert_eq!(a, ["foot", "-o", "main.font=Noto Sans Mono:size=10, Noto Sans Thai:size=10", "htop"]);
        let mut alone = vec!["foot".to_string()];
        terminal_font(&mut alone, 1.0);
        assert_eq!(alone[3..], ["-T", "เทอร์มินัล · Terminal"]);
        let mut b = vec!["phai-files".to_string()];
        terminal_font(&mut b, 1.25);
        assert_eq!(b, ["phai-files"]);
    }
}

pub fn set_server(on: bool) {
    SERVER.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Running from the CD or a USB stick: set once at start (phai-display, from `live_cd`).
static LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_live(on: bool) {
    LIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Running from the CD: the program panel offers the installer (trying Phai, ลองใช้ก่อน).
pub fn live() -> bool {
    LIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Running as Phai Server's desktop.
pub fn server() -> bool {
    SERVER.load(std::sync::atomic::Ordering::Relaxed)
}

/// Phai Server's programs: every program of the Desktop, and the services' own, which have a panel of
/// their own ([`is_service`]; the owner, 2026-12-22: "server จะต่างจาก desktop ตรงที่มัน มีให้บริการในส่วน
/// server เท่านั้นเอง").
pub const SERVER_APPS: [App; 40] = [
    App { th: "โปรแกรม", en: "Programs", cmd: "programs", icon: "help" },
    App { th: "ตั้งค่าไผ่", en: "Phai Settings", cmd: "settings", icon: "settings" },
    // the Server's own panel, beside โปรแกรม: every program of a service (the owner, 2026-12-22: "มันจะมี 2
    // panel นะ โปรแกรมในเครื่อง กับ ส่วนของ server")
    App { th: "บริการเซิร์ฟเวอร์", en: "Server Services", cmd: "services", icon: "services" },
    App { th: "จัดการเซิร์ฟเวอร์ไผ่", en: "Phai Server Manager", cmd: "server-manager", icon: "server" },
    // as Windows Server has File Explorer and Notepad: the machine's files, shares, logs and its
    // settings' files (the owner, 2026-12-07: "Do this list")
    App { th: "ไฟล์ไผ่", en: "Phai Files", cmd: "phai-files", icon: "files" },
    App { th: "สมุดจดไผ่", en: "Phai Notes", cmd: "phai-notes", icon: "text" },
    // each role's own program (decision 50); its name is the program's, never its file's (the owner)
    App { th: "แจกที่อยู่ไผ่", en: "Phai DHCP", cmd: "phai-roles dhcp", icon: "dhcp" },
    App { th: "ชื่อเครื่องไผ่", en: "Phai DNS", cmd: "phai-roles dns", icon: "dns" },
    App { th: "เว็บเซิร์ฟเวอร์ไผ่", en: "Phai Web", cmd: "phai-roles web", icon: "web" },
    App { th: "ฐานข้อมูลไผ่", en: "Phai SQL", cmd: "phai-roles sql", icon: "sql" },
    App { th: "จดหมายไผ่", en: "Phai Mail", cmd: "phai-roles mail", icon: "mail" },
    // ทางเข้าออฟฟิศ (docs/vpn.md วพ4): the shield the owner chose on 2026-12-13
    App { th: "ทางเข้าออฟฟิศ", en: "Phai VPN", cmd: "phai-roles vpn", icon: "vpn" },
    // the office's printers (blueprint 10.2 พม4): Studio's ribbon icon print.svg, as Phai Users' is
    App { th: "งานพิมพ์ไผ่", en: "Phai Print", cmd: "phai-roles print", icon: "print" },
    App { th: "ใบรับรองไผ่", en: "Phai Certificates", cmd: "phai-roles cert", icon: "cert" },
    // Phai Desk's relay, the office's own (decision 50, docs/decisions.md 2026-12-21): รีโมทไผ่'s mark
    App { th: "ศูนย์รีโมทไผ่", en: "Phai Desk Centre", cmd: "phai-roles desk", icon: "desk" },
    // the server's network cards, each from DHCP or fixed (เครือข่าย's own program)
    App { th: "เครือข่ายไผ่", en: "Phai Network", cmd: "phai-roles net", icon: "net" },
    // the ports open to the network (phai-fw's firewall.conf), the firewall's own program
    App { th: "ไฟร์วอลล์ไผ่", en: "Phai Firewall", cmd: "phai-roles fw", icon: "fw" },
    // the clock kept by phai-ntp and the servers it asks
    App { th: "นาฬิกาไผ่", en: "Phai Clock", cmd: "phai-roles time", icon: "clock" },
    // who may come in by SSH and how (sshd_config, read by phai-ssh)
    App { th: "รีโมทคำสั่งไผ่", en: "Phai SSH", cmd: "phai-roles ssh", icon: "ssh" },
    // the jobs run at their times (phai-cron)
    App { th: "ตั้งเวลาไผ่", en: "Phai Schedule", cmd: "phai-roles cron", icon: "cron" },
    // the office's people, groups and shared folders' rights (phaid's directory; the page /phai/people's form)
    App { th: "ไดเรกทอรีไผ่", en: "Phai Directory", cmd: "phai-roles dir", icon: "dir" },
    App { th: "ไผ่มีอะไรให้", en: "About Phai", cmd: "about", icon: "help" },
    App { th: "เทอร์มินัลผู้ดูแล", en: "Admin terminal", cmd: "admin-terminal", icon: "terminal" },
    App { th: "ล็อกหน้าจอ", en: "Lock screen (Win+L)", cmd: "lock", icon: "key" },
    App { th: "ติดตั้งไผ่", en: "Phai Setup", cmd: "setup", icon: "install" },
    // the server's own (root's) SSH keys, after the owner's password; a person's own from their desk
    App { th: "กุญแจ SSH ผู้ดูแล", en: "Admin SSH keys", cmd: "admin-keys", icon: "keys" },
    // what ตั้งค่าไผ่ and ไฟล์ไผ่ open on both editions (roles/common.list), in the menu too (2026-12-19)
    App { th: "ศูนย์โปรแกรมไผ่", en: "Phai Software", cmd: "phai-center", icon: "center" },
    App { th: "ผู้ใช้ไผ่", en: "Phai Users", cmd: "users", icon: "users" },
    App { th: "ฟอนต์ไผ่", en: "Phai Fonts", cmd: "phai-font-manager", icon: "fonts" },
    App { th: "ดูรูปไผ่", en: "Phai Photos", cmd: "phai-view", icon: "photos" },
    App { th: "เครื่องคิดเลขไผ่", en: "Phai Calculator", cmd: "phai-calc", icon: "calc" },
    App { th: "คู่มือไผ่", en: "Phai Guide", cmd: "phai-help", icon: "guide" },
    App { th: "เพลงไผ่", en: "Phai Music", cmd: "phai-music", icon: "music" },
    App { th: "วิดีโอไผ่", en: "Phai Video", cmd: "phai-player", icon: "media" },
    // a person's own, as on the Desktop: the Server is the Desktop and its services (2026-12-22)
    App { th: "เทอร์มินัล", en: "Terminal", cmd: "foot", icon: "terminal" },
    App { th: "จับภาพจอไผ่", en: "Phai Screenshot", cmd: "screenshot", icon: "screenshot" },
    App { th: "บันทึกจอไผ่", en: "Phai Capture", cmd: "record", icon: "capture" },
    App { th: "กุญแจ SSH ไผ่", en: "Phai SSH Keys", cmd: "phai-keys", icon: "keys" },
    App { th: "ออกจากระบบ", en: "Log out", cmd: "logout", icon: "user" },
    // หนามไผ่ (the repository phai-security, 2026-12-31): the book of who did what here, root's to read, after the password
    App { th: "หนามไผ่", en: "Phai Security", cmd: "phai-security-window", icon: "security" },
];

/// The program a menu line starts; None for what phai-display does itself.
pub fn program_of(cmd: &str) -> Option<&str> {
    match cmd {
        "programs" | "services" | "settings" | "server-manager" | "about" | "lock" | "setup" | "logout" | "screenshot" | "record" => None,
        "admin-terminal" => Some("foot"),
        "admin-keys" => Some("phai-keys"),
        "users" => Some("phai-users"),
        _ => cmd.split_whitespace().next(),
    }
}

/// The program behind a line that no CD carries (roles/common.list, 2026-12-23): its line shows only
/// where a person has installed it, on the live CD too.
fn service_of(cmd: &str) -> Option<&'static str> {
    match cmd {
        "phai-roles sql" => Some("/usr/local/bin/phai-sql-server"),
        "phai-roles desk" => Some("/usr/local/bin/phai-desk-relay"),
        // a program of a repository of its own, given out when the owner says
        "phai-security-window" => Some("/usr/local/bin/phai-security-window"),
        _ => None,
    }
}

/// Whether what a menu line starts is on this machine: a line that cannot open is not shown (the
/// owner, 2026-12-19: "มีบางเมนู ที่มันเปิดไม่ได้"). The live CD shows all: its big programs come with
/// the installation, and pressing one says so. Off Linux (tests, pictures) all are shown.
fn can_open(cmd: &str) -> bool {
    if cfg!(target_os = "linux") && service_of(cmd).is_some_and(|p| !std::path::Path::new(p).is_file()) {
        return false;
    }
    !cfg!(target_os = "linux") || live() || program_of(cmd).is_none_or(|p| ["/usr/local/bin", "/usr/bin", "/bin", "/usr/local/sbin", "/usr/sbin", "/sbin"].iter().any(|d| std::path::Path::new(d).join(p).exists()))
}

/// Whether a program of the list is on this machine. Wine left the Desktop's CD on 2026-12-14 (the
/// owner: "ไม่เอาโปรแกรมที่ไม่ใช่ linux มาติดตั้งละ", "เอาออกด้วย"), and nothing was deleted: its entry
/// (Wine's file manager) shows again wherever `wine` is installed.
pub fn present(cmd: &str, wine: bool) -> bool {
    !cmd.starts_with("wine ") || wine
}

/// Whether `wine` is on this machine (looked at once: installing it takes a new session).
pub fn wine_here() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HERE.get_or_init(|| ["/usr/bin/wine", "/usr/local/bin/wine"].iter().any(|p| std::path::Path::new(p).exists()))
}

/// The edition's own programs that are on this machine now: one of Phai's taken off (removing.rs) is no longer among them.
fn own_apps(server: bool) -> Vec<App> {
    let copy = |a: &App| App { th: a.th, en: a.en, cmd: a.cmd, icon: a.icon };
    if server {
        return SERVER_APPS.iter().filter(|a| can_open(a.cmd)).map(copy).collect();
    }
    let wine = wine_here();
    APPS.iter().filter(|a| present(a.cmd, wine) && can_open(a.cmd)).map(copy).collect()
}

/// Asks for the programs to be read again at once (one was just taken off).
pub fn look_again() {
    LOOK.store(true, std::sync::atomic::Ordering::Relaxed);
}
static LOOK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The dock's first tiles of the Desktop: its first DOCK_APPS programs, less those not here.
fn desktop_dock() -> usize {
    let wine = wine_here();
    APPS[..DOCK_APPS].iter().filter(|a| present(a.cmd, wine) && can_open(a.cmd)).count()
}

/// The programs of this edition, the dock's first ones first.
pub fn apps() -> &'static [App] {
    apps_for(server())
}

/// The programs of the Server (true) or the Desktop.
pub fn apps_for(server: bool) -> &'static [App] {
    with_installed_apps(server)
}

/// How many of each edition's list are its own programs (the Desktop's, the Server's).
static OWN: [std::sync::atomic::AtomicUsize; 2] = [const { std::sync::atomic::AtomicUsize::new(0) }; 2];

/// The edition's own programs (the Server's when `server`) and, after them, the Windows programs the person installed with
/// `phai-win` (crates/phai-win: one `ID.app` file each, `name=`/`box=`/`exe=`/`icon=` lines, in
/// ~/.local/share/phai-win/apps), then the Linux programs installed (their desktop entries,
/// crate::installed). Read again when one of those folders changes, looked at once a second.
fn with_installed_apps(server: bool) -> &'static [App] {
    use std::sync::Mutex;
    use std::time::{Instant, SystemTime};
    struct Seen {
        looked: Option<Instant>,
        changed: Option<(Option<SystemTime>, Vec<Option<SystemTime>>)>,
        list: &'static [App],
    }
    // one for each edition: a machine is one of them, the tests ask for both
    static SEEN: [Mutex<Seen>; 2] = [const { Mutex::new(Seen { looked: None, changed: None, list: &[] }) }; 2];
    let mut seen = SEEN[server as usize].lock().unwrap_or_else(|e| e.into_inner());
    let again = LOOK.swap(false, std::sync::atomic::Ordering::Relaxed);
    if !again && seen.looked.is_some_and(|t| t.elapsed().as_secs() < 1) {
        return seen.list;
    }
    seen.looked = Some(Instant::now());
    let home = person_home();
    let dir = home.as_ref().map(|h| h.join(".local/share/phai-win/apps"));
    let data = crate::installed::data_dirs(home.as_deref());
    let time = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let changed = Some((dir.as_deref().and_then(time), data.iter().map(|d| time(&d.join("applications"))).chain([time(std::path::Path::new("/usr/local/bin"))]).collect()));
    if !again && changed == seen.changed {
        return seen.list;
    }
    seen.changed = changed;
    let mut found: Vec<(String, String, Option<String>)> = dir
        .and_then(|d| std::fs::read_dir(d).ok())
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let id = e.file_name().to_string_lossy().strip_suffix(".app")?.to_string();
                    let text = std::fs::read_to_string(e.path()).ok()?;
                    let name = text.lines().find_map(|l| l.strip_prefix("name="))?.trim().to_string();
                    // its own icon, a PNG phai-win saved (drawn by `crate::file_icon`)
                    let icon = text.lines().find_map(|l| l.strip_prefix("icon=")).map(|i| i.trim().to_string()).filter(|i| i.starts_with('/') && i.ends_with(".png"));
                    Some((name, id, icon))
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    let mut list = own_apps(server);
    OWN[server as usize].store(list.len(), std::sync::atomic::Ordering::Relaxed);
    for (name, id, icon) in found {
        // leaked: a few bytes for each program installed while the desktop runs
        let name: &'static str = Box::leak(name.into_boxed_str());
        let cmd: &'static str = Box::leak(format!("phai-win run {id}").into_boxed_str());
        let icon: &'static str = match icon {
            Some(i) => Box::leak(i.into_boxed_str()),
            None => "window",
        };
        list.push(App { th: name, en: "Windows", cmd, icon });
    }
    // the Linux programs, less those Phai's own list has (foot, mpv...)
    let own = |id: &str| APPS.iter().chain(&SERVER_APPS).any(|a| a.cmd.split_whitespace().next() == Some(id));
    let programs = crate::installed::scan(&data, own);
    for p in &programs {
        let leak = |s: &str| -> &'static str { Box::leak(s.to_string().into_boxed_str()) };
        list.push(App { th: leak(&p.th), en: leak(&p.en), cmd: leak(&p.cmd()), icon: leak(&p.icon) });
    }
    crate::installed::set(programs);
    seen.list = Box::leak(list.into_boxed_slice());
    seen.list
}

/// The home of the person named in /etc/phai/desktop-user.
fn person_home() -> Option<std::path::PathBuf> {
    let name = std::fs::read_to_string(crate::account::DESKTOP_USER).ok()?;
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let a = crate::account::find(&passwd, &group, name.trim())?;
    Some(std::path::PathBuf::from(&a.home))
}

/// How many tiles the dock's pinned programs take.
pub fn dock_apps() -> usize {
    pinned().len()
}

/// The dock's programs as set in ตั้งค่า (`dock = CMD` lines in desktop.conf, by command so the
/// list holds when programs are added); None: the edition's own. The owner, 2026-12-07: "กลุ่ม
/// icon น่าจะมี pin/unpin ด้วย แต่ start menu unpin ไม่ได้".
static PINS: std::sync::RwLock<Option<Vec<String>>> = std::sync::RwLock::new(None);

/// At most this many pinned (a desktop.conf written by hand with thousands of lines stays small;
/// the dock shows what fits the screen, the rest are in the program panel).
pub const MAX_PINS: usize = 32;

pub fn set_pins(cmds: Option<Vec<String>>) {
    *PINS.write().unwrap_or_else(|e| e.into_inner()) = cmds;
}

/// The dock's tiles, as indices into `apps()`: ไผ่ (the program panel) always first.
pub fn pinned() -> Vec<usize> {
    let pins = PINS.read().unwrap_or_else(|e| e.into_inner());
    // ไผ่, แผงควบคุม, บริการเซิร์ฟเวอร์, จัดการเซิร์ฟเวอร์, ไฟล์ on a Server (as Windows Server pins Server Manager and Explorer)
    let list = apps();
    let mut v = pins_among(list, pins.as_deref(), if server() { 5 } else { desktop_dock() });
    v.retain(|&i| on_this_machine(list[i].cmd, live()));
    // the Server's browser on its dock, as its design says (เบราว์เซอร์ไผ่ · Phai Browser; Firefox ESR in Phai's
    // frame until Phai Browser comes on the CD): the Desktop's shows by being installed, the Server's dock
    // keeps no installed programs, so it is pinned there by default
    if server() && pins.is_none() {
        if let Some(b) = browser_in(list).filter(|b| !v.contains(b)) {
            v.push(b);
        }
    }
    v
}

/// The web browser among `list`: Phai Browser where it is installed, else Firefox (ESR); None: neither.
pub fn browser_in(list: &[App]) -> Option<usize> {
    let id = |a: &App| a.cmd.strip_prefix(crate::installed::CMD).or(Some(a.cmd).filter(|c| !c.contains(' ')));
    // a desktop entry's id, bare or reverse-DNS (org.mozilla.firefox-esr)
    let is = |a: &App, names: &[&str]| id(a).is_some_and(|i| names.iter().any(|n| i == *n || i.ends_with(&format!(".{n}"))));
    list.iter().position(|a| is(a, &["phai-browser"])).or_else(|| list.iter().position(|a| is(a, &["firefox-esr", "firefox"])))
}

/// `cmds` found among `list`, each once, those no longer there left out, the first (ไผ่) always
/// first; with no `cmds`, the first `default`.
pub fn pins_among(list: &[App], cmds: Option<&[String]>, default: usize) -> Vec<usize> {
    let mut v: Vec<usize> = Vec::new();
    if list.is_empty() {
        return v;
    }
    v.push(0);
    match cmds {
        None => v.extend(1..default.min(list.len())),
        Some(cmds) => {
            for c in cmds {
                // a dock pinned before 2026-12-12 holds mpv's command: its place is วิดีโอไผ่'s
                // and one pinned before 2026-12-18 holds ฟอนต์'s old name (phai-fonts): its new one
                let c = if c.starts_with("mpv ") || c == "mpv" {
                    "phai-player"
                } else if c == "phai-fonts" {
                    "phai-font-manager"
                } else {
                    c.as_str()
                };
                if let Some(i) = list.iter().position(|a| a.cmd == c) {
                    if !v.contains(&i) && v.len() < MAX_PINS {
                        v.push(i);
                    }
                }
            }
        }
    }
    v
}

/// The pinned list (commands) with the tile at `from` moved to `to` (the owner, 2026-12-07: "dock
/// move ได้ด้วย"); ไผ่ stays first: it does not move and nothing goes before it.
pub fn pins_moved(cmds: &[String], from: usize, to: usize) -> Vec<String> {
    let mut v = cmds.to_vec();
    if from == 0 || from >= v.len() {
        return v;
    }
    let c = v.remove(from);
    v.insert(to.clamp(1, v.len()), c);
    v
}

/// The dock after its line (the owner, 2026-12-14: "โปรแกรมติดตั้งใหม่ กับ เปิดอยู่ ไม่ต้องแบ่งคั่น", "จะอยู่
/// ตรงนั้นตลอดไป", "เปิดเครื่องมาใหม่ ต้องได้แบบก่อนปิดทุกครั้ง"): the programs the person installed, each
/// on the dock from the moment it is installed until it is removed, in the order kept here
/// (`installed = CMD` lines in desktop.conf). The programs open that are on neither list come
/// between the line and these, for as long as they are open.
///
/// The dock shows the [`DOCK_NEW`] newest of them (the owner, 2026-12-27: "ใน dock ให้แสดงโปรแกรมติดตั้งล่าสุดแค่ 5
/// โปรแกรม"); the others are in the program panel, their order kept, so none of them is taken for a new one.
static KEPT: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());
/// A program was installed since desktop.conf was written: phai-display writes it again.
static KEPT_NEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// At most this many kept (a desktop.conf written by hand stays small; the dock shows what fits).
pub const MAX_KEPT: usize = 256;

/// The programs after the dock's line that are shown: the first this many of those kept, the newest installed first.
pub const DOCK_NEW: usize = 5;

pub fn set_kept(cmds: Vec<String>) {
    *KEPT.write().unwrap_or_else(|e| e.into_inner()) = cmds;
}

/// The installed programs' order as it is now, to be written to desktop.conf.
pub fn kept_cmds() -> Vec<String> {
    kept_all().iter().map(|&i| apps()[i].cmd.to_string()).collect()
}

/// Whether a program was installed since desktop.conf was written (and forget it).
pub fn kept_changed() -> bool {
    KEPT_NEW.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// The programs the person installed, as indices into `apps()`: those past the edition's own. LibreOffice's
/// come with the Desktop (2026-12-19), so they wait in the program panel and are not put on everyone's dock.
pub fn installed_apps() -> Vec<usize> {
    if server() {
        return Vec::new();
    }
    let list = apps();
    // (read after `apps`, which counts them)
    let own = OWN[0].load(std::sync::atomic::Ordering::Relaxed);
    (own..list.len()).filter(|&i| !with_the_desktop(list[i].cmd)).collect()
}

/// Whether installed program `cmd` came with the Desktop's CD, not by the person's choice.
fn with_the_desktop(cmd: &str) -> bool {
    cmd.strip_prefix(crate::installed::CMD).is_some_and(|id| id.starts_with("libreoffice-"))
}

/// The Server's dock carries the browser by default: Phai Browser where installed, else Firefox ESR's entry;
/// nothing when neither is there, and a dock the person set is kept as it is.
#[test]
fn the_server_s_dock_has_the_browser() {
    let app = |cmd: &'static str| App { th: "", en: "", cmd, icon: "" };
    let ff = [app("programs"), app("settings"), app("app org.mozilla.firefox-esr"), app("app libreoffice-writer")];
    assert_eq!(browser_in(&ff), Some(2));
    assert_eq!(browser_in(&[app("programs"), app("app firefox-esr")]), Some(1));
    assert_eq!(browser_in(&[app("app firefox"), app("app phai-browser")]), Some(1), "Phai Browser first");
    assert_eq!(browser_in(&[app("phai-browser")]), Some(0));
    assert_eq!(browser_in(&[app("programs"), app("phai-files"), app("app firefox-developer-tools-x")]), None);
    assert_eq!(browser_in(&[]), None);
}

#[test]
fn office_stays_off_the_dock() {
    assert!(with_the_desktop("app libreoffice-writer") && !with_the_desktop("app org.mozilla.firefox-esr") && !with_the_desktop("libreoffice-writer"));
}

/// Takes `cmd` off the dock's programs after the line (เอาออกจาก dock): an installed one goes behind the others (left out of
/// the list it would be taken for a new one and come first).
pub fn unkeep(cmd: &str) {
    let installed = installed_apps().iter().any(|&i| apps()[i].cmd == cmd);
    let mut cmds = KEPT.write().unwrap_or_else(|e| e.into_inner());
    cmds.retain(|c| c != cmd);
    if installed {
        cmds.push(cmd.to_string());
    }
    drop(cmds);
    KEPT_NEW.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Program `cmd` was opened and its window closed: its tile stays on the dock after the line, where one press opens it
/// again, until it is taken off (เอาออกจาก dock).
pub fn stays(cmd: &str) {
    let (list, pins, shown) = (apps(), pinned(), kept());
    if !on_this_machine(cmd, live()) {
        return;
    }
    let mut cmds = KEPT.write().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = stays_in(list, &cmds, &pins, &shown, cmd) {
        *cmds = v;
        KEPT_NEW.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// [`KEPT`] once `cmd` was closed: first, so it is seen; None when it is on the dock already (`pins`, `shown`: indices into
/// `list`) or no program of the list.
pub fn stays_in(list: &[App], cmds: &[String], pins: &[usize], shown: &[usize], cmd: &str) -> Option<Vec<String>> {
    let i = list.iter().position(|a| a.cmd == cmd)?;
    if pins.contains(&i) || shown.contains(&i) {
        return None;
    }
    let mut v = vec![cmd.to_string()];
    v.extend(cmds.iter().filter(|c| *c != cmd).cloned());
    v.truncate(MAX_KEPT);
    Some(v)
}

/// Whether `i` is among the programs after the line.
pub fn is_kept(i: usize) -> bool {
    kept().contains(&i)
}

/// The installer belongs to the CD: an installed machine never shows it, whatever its desktop.conf
/// remembers (2026-12-23: installed from ลองใช้ก่อน, the machine kept the CD's dock and ติดตั้งไผ่ opened there).
pub fn on_this_machine(cmd: &str, live_cd: bool) -> bool {
    live_cd || cmd != "setup"
}

/// The programs on the dock after its line, as indices into `apps()`: the newest [`DOCK_NEW`].
pub fn kept() -> Vec<usize> {
    let mut v = kept_all();
    v.truncate(DOCK_NEW);
    v
}

/// Where a tile let go after the line goes among those kept: always among the shown ones, never just past them.
pub fn kept_place(at: usize) -> usize {
    at.min(DOCK_NEW - 1)
}

/// Every program the dock could show after its line, in its order: those past [`DOCK_NEW`] are not on it.
fn kept_all() -> Vec<usize> {
    let (list, pins, mut installed) = (apps(), pinned(), installed_apps());
    // several not seen before (a first start, or many installed at once): the newest first
    installed.sort_by_key(|&i| std::cmp::Reverse(crate::installed::find(list[i].cmd).map_or(0, |p| p.when)));
    let mut cmds = KEPT.write().unwrap_or_else(|e| e.into_inner());
    let v: Vec<usize> = kept_among(list, &cmds, &pins, &installed).into_iter().filter(|&i| on_this_machine(list[i].cmd, live())).collect();
    let now: Vec<String> = v.iter().map(|&i| list[i].cmd.to_string()).collect();
    if now.iter().any(|c| !cmds.contains(c)) {
        KEPT_NEW.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    // the newly installed to the front, as shown; a program removed stays in the list until it is
    // written again (it may come back)
    let new: Vec<String> = now.into_iter().filter(|c| !cmds.contains(c)).collect();
    for c in new.into_iter().rev() {
        cmds.insert(0, c);
    }
    v
}

/// The programs after the line: the `installed` not in `cmds` (installed since) first, as one opens a
/// program just installed (the owner, 2026-12-14: "โปรแกรมติดตั้งใหม่ จะอยู่แรกสุด เพราะเขาเปิดโปรแกรมหลังติดตั้งไง"),
/// then those `cmds` keeps (installed, or opened once) in its order; each once, those pinned left out
/// (they are main programs).
pub fn kept_among(list: &[App], cmds: &[String], pins: &[usize], installed: &[usize]) -> Vec<usize> {
    let mut v: Vec<usize> = Vec::new();
    let mine = |i: usize| installed.contains(&i) && !pins.contains(&i);
    for &i in installed {
        if mine(i) && !cmds.iter().any(|c| c == list[i].cmd) && !v.contains(&i) && v.len() < MAX_KEPT {
            v.push(i);
        }
    }
    for c in cmds {
        if let Some(i) = list.iter().position(|a| a.cmd == *c) {
            if !pins.contains(&i) && !v.contains(&i) && v.len() < MAX_KEPT {
                v.push(i);
            }
        }
    }
    for &i in installed {
        if mine(i) && !v.contains(&i) && v.len() < MAX_KEPT {
            v.push(i);
        }
    }
    v
}

/// Where a tile held on the dock goes when it is let go (the owner, 2026-12-14: "ถ้าหยิบ icon เปิดใหม่ มา
/// วางที่โปรแกรมหลักล่ะ?"): `before` the line, it is a main program at `at` (ไผ่ stays first); after it, it
/// is among those after the line at `at`, and stays there. `cmd` is the program; returns the main
/// programs and those after the line.
pub fn dropped(pins: &[String], kept: &[String], cmd: &str, before: bool, at: usize) -> (Vec<String>, Vec<String>) {
    let (mut p, mut k) = (pins.to_vec(), kept.to_vec());
    if cmd == "programs" {
        return (p, k);
    }
    p.retain(|c| c != cmd);
    k.retain(|c| c != cmd);
    if before {
        if p.len() < MAX_PINS {
            p.insert(at.clamp(1, p.len().max(1)), cmd.to_string());
        } else {
            k.insert(0, cmd.to_string());
        }
    } else {
        k.insert(at.min(k.len()), cmd.to_string());
    }
    (p, k)
}

/// The pinned list with `cmd` pinned (at the end) or unpinned; ไผ่ is never unpinned.
pub fn pins_with(cmd: &str, pin: bool) -> Vec<String> {
    let mut v: Vec<String> = pinned().iter().map(|&i| apps()[i].cmd.to_string()).collect();
    if pin {
        if !v.iter().any(|c| c == cmd) && v.len() < MAX_PINS {
            v.push(cmd.to_string());
        }
    } else if cmd != "programs" {
        v.retain(|c| c != cmd);
    }
    v
}

// No Firefox, Thunderbird or LibreOffice (the owner, 2026-12-06: "เราต้องถอดออกทั้งหมด เพราะฉันจะเขียนด้วย
// rust ทั้งหมด"): the web, mail and office come back as Phai's own, in Rust through Phai Studio.
pub const APPS: [App; 26] = [
    App { th: "โปรแกรม", en: "Programs", cmd: "programs", icon: "help" },
    App { th: "ตั้งค่าไผ่", en: "Phai Settings", cmd: "settings", icon: "settings" },
    // ไฟล์ is Phai's own since 2026-12-07 (phai-files, made through Studio), in Thunar's place
    App { th: "ไฟล์ไผ่", en: "Phai Files", cmd: "phai-files", icon: "files" },
    // วิดีโอไผ่ · Phai Video (phai-player, ภ2, 2026-12-12) in mpv's place; music is เพลงไผ่'s
    App { th: "วิดีโอไผ่", en: "Phai Video", cmd: "phai-player", icon: "media" },
    App { th: "ดูรูปไผ่", en: "Phai Photos", cmd: "phai-view", icon: "photos" },
    App { th: "สะพานไผ่", en: "Saphan Phai", cmd: "wine winefile", icon: "saphan" },
    App { th: "เครื่องคิดเลขไผ่", en: "Phai Calculator", cmd: "phai-calc", icon: "calc" },
    App { th: "สมุดจดไผ่", en: "Phai Notes", cmd: "phai-notes", icon: "text" },
    App { th: "เทอร์มินัล", en: "Terminal", cmd: "foot", icon: "terminal" },
    // past the dock's first nine: its icon is the bamboo, as ไผ่'s (the programs) is, and the dock
    // showed two bamboos (the owner, 2026-12-06: "ทำไมมี phai icon ขึ้น 2 ที่?")
    App { th: "ไผ่มีอะไรให้", en: "About Phai", cmd: "about", icon: "help" },
    App { th: "เทอร์มินัลผู้ดูแล", en: "Admin terminal", cmd: "admin-terminal", icon: "terminal" },
    App { th: "ล็อกหน้าจอ", en: "Lock screen (Win+L)", cmd: "lock", icon: "key" },
    App { th: "ติดตั้งไผ่", en: "Phai Setup", cmd: "setup", icon: "install" },
    App { th: "จับภาพจอไผ่", en: "Phai Screenshot", cmd: "screenshot", icon: "screenshot" },
    App { th: "บันทึกจอไผ่", en: "Phai Capture", cmd: "record", icon: "capture" },
    App { th: "คู่มือไผ่", en: "Phai Guide", cmd: "phai-help", icon: "guide" },
    App { th: "ศูนย์โปรแกรมไผ่", en: "Phai Software", cmd: "phai-center", icon: "center" },
    // last, so no program's place in the list moves
    App { th: "ออกจากระบบ", en: "Log out", cmd: "logout", icon: "user" },
    App { th: "ผู้ใช้ไผ่", en: "Phai Users", cmd: "users", icon: "users" },
    // the machine's fonts, looked at, installed and taken out (phai-font-manager, 2026-12-11)
    App { th: "ฟอนต์ไผ่", en: "Phai Fonts", cmd: "phai-font-manager", icon: "fonts" },
    // programs of other families, each in a room of its own (phai-universal, 2026-12-30)
    App { th: "ป่าไผ่", en: "Phai Universal", cmd: "phai-universal", icon: "universal" },
    // เพลงไผ่ · Phai Music (phai-music, ด8, 2026-12-11)
    App { th: "เพลงไผ่", en: "Phai Music", cmd: "phai-music", icon: "music" },
    // กุญแจ SSH ไผ่ (phai-keys, 2026-12-15): the person's own SSH key and the keys that may log in as
    // them; its root's, after the owner's password (จัดการเซิร์ฟเวอร์ > ผู้ใช้และ SSH)
    App { th: "กุญแจ SSH ไผ่", en: "Phai SSH Keys", cmd: "phai-keys", icon: "keys" },
    App { th: "กุญแจ SSH ผู้ดูแล", en: "Admin SSH keys", cmd: "admin-keys", icon: "keys" },
    // the network cards, each from DHCP or at a fixed address: one of a Server's services, a program of the machine here
    // (the owner, 2026-12-29)
    App { th: "เครือข่ายไผ่", en: "Phai Network", cmd: "phai-roles net", icon: "net" },
    // หนามไผ่ (the repository phai-security, 2026-12-31): the book of who did what here, root's to read, after the password
    App { th: "หนามไผ่", en: "Phai Security", cmd: "phai-security-window", icon: "security" },
];

/// Which of APPS a command line is (by its `cmd`).
pub fn app_index(cmd: &str) -> Option<usize> {
    apps().iter().position(|a| a.cmd == cmd)
}

/// Whose a window is, for the dock: one of APPS, or another program by its app id (or title).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    App(usize),
    Other(String),
}

/// The picture of a window of Phai's own that is no program's (เกี่ยวกับเครื่องนี้: the one its menu line has); none for a
/// program Phai does not know.
pub fn own_icon(id: &str) -> &'static str {
    if id == "phai-machine" { "help" } else { "" }
}

/// Words in an app id (xdg_toplevel.set_app_id) that say which of APPS a window belongs to: the
/// ids seen on the VM (phai-calc, phai-notes, phai-files, firefox, winefile.exe...).
const OWNERS: [(&str, &str); 33] = [
    ("phai-files", "phai-files"),
    ("phai-music", "phai-music"),
    ("phai-player", "phai-player"),
    // the Server roles' own programs (phai-roles: app ids phai-dhcp, phai-dns, phai-web) and ผู้ใช้
    ("phai-dhcp", "phai-roles dhcp"),
    ("phai-dns", "phai-roles dns"),
    ("phai-web", "phai-roles web"),
    ("phai-sql", "phai-roles sql"),
    ("phai-mail-server", "phai-roles mail"),
    ("phai-vpn", "phai-roles vpn"),
    ("phai-print", "phai-roles print"),
    ("phai-desk-centre", "phai-roles desk"),
    ("phai-certificates", "phai-roles cert"),
    ("phai-network", "phai-roles net"),
    ("phai-firewall", "phai-roles fw"),
    ("phai-clock", "phai-roles time"),
    ("phai-ssh", "phai-roles ssh"),
    ("phai-schedule", "phai-roles cron"),
    ("phai-directory", "phai-roles dir"),
    ("phai-users", "users"),
    ("phai-keys", "phai-keys"),
    ("mpv", "mpv --player-operation-mode=pseudo-gui"),
    ("phai-view", "phai-view"),
    ("phai-font-manager", "phai-font-manager"),
    ("phai-universal", "phai-universal"),
    ("phai-security", "phai-security-window"),
    ("phai-help", "phai-help"),
    ("phai-center", "phai-center"),
    (".exe", "wine winefile"),
    ("wine", "wine winefile"),
    ("phai-calc", "phai-calc"),
    ("phai-notes", "phai-notes"),
    ("admin-terminal", "admin-terminal"),
    ("foot", "foot"),
];

pub fn owner(app_id: &str, title: &str) -> Owner {
    // a program installed names its windows exactly, so it is asked before the words below
    if let Some(i) = crate::installed::of_window(app_id).and_then(|cmd| app_index(&cmd)) {
        return Owner::App(i);
    }
    let id = app_id.to_lowercase();
    for (word, cmd) in OWNERS {
        if id.contains(word) {
            if let Some(i) = app_index(cmd) {
                return Owner::App(i);
            }
        }
    }
    Owner::Other(if app_id.is_empty() { title.to_string() } else { app_id.to_string() })
}

/// The dock's tiles after its line: every other program with windows open, once each, in the
/// order given (the order they were opened), then the installed programs, open or not.
pub fn extras(owners: &[Owner]) -> Vec<Owner> {
    after_line(owners, &pinned(), &kept()).0
}

/// The tiles after the line for main programs `pins` and installed `kept`, and how many of them are
/// the programs open from elsewhere (the first ones).
pub fn after_line(owners: &[Owner], pins: &[usize], kept: &[usize]) -> (Vec<Owner>, usize) {
    let mut v: Vec<Owner> = Vec::new();
    for o in owners {
        if matches!(o, Owner::App(i) if pins.contains(i) || kept.contains(i)) || v.contains(o) {
            continue;
        }
        v.push(o.clone());
    }
    let open = v.len();
    v.extend(kept.iter().map(|&i| Owner::App(i)));
    (v, open)
}

/// The apps a search finds, by Thai or English name.
pub fn find(query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    (0..apps().len()).filter(|&i| q.is_empty() || apps()[i].th.contains(&q) || apps()[i].en.to_lowercase().contains(&q) || apps()[i].cmd.contains(&q)).collect()
}

/// A window to draw.
pub struct WinView<'a> {
    pub title: &'a str,
    /// Where its content is on the screen (the frame's title bar is above it).
    pub rect: Rect,
    /// The picture: pixels, their width, the part that is the window (in units), and that part in
    /// the buffer's pixels (2x a program drawing at 200 %, 1.5x one at 150 % with a viewport).
    pub pic: Option<(&'a [u32], usize, Rect, Rect)>,
    /// The program's picture is see-through (phai-wayland's `Picture::see_through`): the frost is
    /// drawn under all of it, not only under the title bar.
    pub clear: bool,
    pub active: bool,
    /// A built-in panel's lines instead of a picture.
    pub lines: &'a [String],
    /// The installer, a built-in window.
    pub setup: Option<&'a Setup>,
    /// Phai draws its frame (title, lights); false: the program draws its own.
    pub framed: bool,
    /// The showcase (ไผ่มีอะไรให้), a built-in window (showcase.phf).
    pub showcase: bool,
    /// เกี่ยวกับเครื่องนี้, a built-in window (about.phf).
    pub machine: Option<&'a crate::about::Machine>,
    /// แผงควบคุม: the Studio form's Live (control_panel.phf).
    pub control: Option<&'a phai_surface::Live>,
    /// The owner's password asked before something runs as root, a built-in window.
    pub sudo: Option<&'a Sudo>,
    /// จัดการเซิร์ฟเวอร์ (Phai Server), a built-in window.
    pub server: Option<&'a ServerView>,
    /// Subsurfaces and popups over it: pixels, width, height, where on the screen, a popup (shadow).
    pub extras: Vec<(&'a [u32], usize, usize, i32, i32, bool, (usize, usize))>,
}

/// Which part of a window frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Title,
    Close,
    Maximize,
    Minimize,
    /// An edge or a corner to size it by: xdg_toplevel's resize_edge (top 1, bottom 2, left 4, right 8, a corner two of them).
    Edge(u32),
    Content,
}

/// Windows fading in or out where they stand, or pouring to or from their dock tile (the genie,
/// when chosen in ตั้งค่า): see Scene::ghosts. phai-display also draws them by themselves, over a
/// picture of the screen kept from before, so a fading window costs only its own pixels.
#[allow(clippy::type_complexity)]
///
/// A ghost that is [`Moved`] goes from `from` to `to` (maximize, restore), whole and clear, while the program's window, hidden
/// under it, takes its new size: its frame grows, and the words in it keep their size.
pub fn draw_ghosts(c: &mut Canvas, ghosts: &[Ghost<'_>]) {
    for &(px, pw, ph, from, to, t, moved) in ghosts {
        match (to, moved) {
            (Some(to), Some(m)) => {
                let r = morph_rect(from, to, t);
                // arrived: it melts into the window under it, which has its own shadow
                let a = 2.0 - t.clamp(1.0, 2.0);
                if t <= 1.0 {
                    c.shadow(r, FRAME_R, 18.0, 6, 0.4);
                }
                if m.stretch {
                    c.picture_scaled(px, pw, ph, r, a);
                } else {
                    let lights = (button(Rect::new(0, title_h(), 600, 400), 2).x - 600).abs() as f32 + 8.0;
                    c.picture_fitted((px, pw, ph), r, FRAME_R, m.framed.then_some((title_h() as f32, lights)), a);
                }
            }
            (Some(tile), None) => c.genie(px, pw, ph, from, tile, t),
            (None, _) => {
                let a = fading(t);
                if a > 0.15 {
                    c.shadow(from, FRAME_R, 18.0, 6, 0.4 * a);
                }
                c.picture_scaled(px, pw, ph, from, a);
            }
        }
    }
}

/// A window's picture on its way (Scene::ghosts): its pixels, width, height, where it was, where it
/// goes (a dock tile, or its new place when it is [`Moved`]), the step (0 to 1; a moved one goes on to 2, melting into the
/// window at its new place), moved.
pub type Ghost<'a> = (&'a [u32], usize, usize, Rect, Option<Rect>, f32, Option<Moved>);

/// A window on its way to a new place and size.
#[derive(Clone, Copy)]
pub struct Moved {
    /// What it shows grows with it ([`grows`]): its picture is drawn larger and larger.
    pub stretch: bool,
    /// Phai draws its frame: its title stays in the middle and its lights at the right.
    pub framed: bool,
}

/// Programs whose window is one picture that grows with it: a film, a photo. In every other the words keep their size.
pub fn grows(app_id: &str) -> bool {
    matches!(app_id, "phai-player" | "phai-view" | "mpv")
}

/// The size a program is told next as its window goes from `from` to `to` in `ms`: where the frame will be when its picture comes
/// (`late`: how long its last one took). None: it is as good as there, and is told its last size.
pub fn next_size(from: Rect, to: Rect, gone: f32, late: f32, ms: f32) -> Option<(i32, i32)> {
    let t = (gone + late) / ms.max(1.0);
    let r = morph_rect(from, to, t);
    (t < 1.0 && ((r.w - to.w).abs() > 8 || (r.h - to.h).abs() > 8)).then_some((r.w, r.h))
}

/// How long a moved window's old picture takes to melt into its new one.
pub const MELT_MS: u64 = 160;
/// The longest a moved window's program is waited for to draw it at its new size.
pub const MORPH_WAIT_MS: u64 = 700;

/// Whether a window that was moved may be shown at its new place: its program has drawn it at the size asked (`wanted`), or
/// at another than it had (`was`: a terminal takes whole letters), or is gone, or has had [`MORPH_WAIT_MS`] and more.
pub fn morph_arrived(now: Option<(i32, i32)>, was: (i32, i32), wanted: (i32, i32), waited_ms: u64) -> bool {
    now.is_none_or(|n| n == wanted || n != was) || waited_ms >= MORPH_WAIT_MS
}

/// How clear a window is on its way in or out, `t` from 0 (as it is) to 1 (gone): it fades where it
/// stands, slowly at first and gently at the end (the owner, 2026-12-05: "ไม่ต้องให้มัน animation
/// ออกมาหรอก คลิกแล้วให้ค่อยๆ หายไป ไม่ใช่หายไปปุบปับ"; before, it flew into its dock tile).
pub fn fading(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The frame around a window's content.
pub fn frame(content: Rect) -> Rect {
    Rect::new(content.x, content.y - title_h(), content.w, content.h + title_h())
}

/// The three lights on the right, from the right: close, maximize, minimize (the owner,
/// 2026-12-02: "ปุ่ม max/mini/close เอาไว้ด้านขวาเหมือนเดิม").
pub fn button(content: Rect, k: i32) -> Rect {
    from_surface(phai_surface::window::light(to_surface(frame(content)), k.clamp(0, 2) as usize))
}

const LIGHTS: [Part; 3] = [Part::Close, Part::Maximize, Part::Minimize];

/// How round a window's corners are with its frame at `f` on a screen `w` wide: none when it reaches both sides, and on its way
/// there less and less, so that nothing jumps when it arrives (the owner, 2027-01-01: "ตอนขยาย ต้องขยายให้สุดเต็มจอเลย").
pub fn corner(f: Rect, w: i32) -> f32 {
    ((f.x.max(0) + (w - f.right()).max(0)) as f32 / 2.0).min(FRAME_R)
}

/// What a window takes on the screen: its frame, or only its content when the program draws its
/// own frame.
pub fn outline(content: Rect, framed: bool) -> Rect {
    if framed { frame(content) } else { content }
}

/// How far outside a window its edge is still taken hold of, and how far inside.
const EDGE_OUT: i32 = 6;
const EDGE_IN: i32 = 2;
/// How long a corner is along both its edges.
const CORNER: i32 = 18;

/// The edge or corner of a window of outline `f` at (x, y), in eight directions (the owner, 2026-12-28: "ขยายหน้าต่าง 8 ทิศทาง
/// เลย"): a band along its outside, little of the inside, so a program's scrollbar at its edge is still its own.
pub fn edge_of(f: Rect, x: i32, y: i32) -> Option<u32> {
    let inner = Rect::new(f.x + EDGE_IN, f.y + EDGE_IN, f.w - 2 * EDGE_IN, f.h - 2 * EDGE_IN);
    let grip = Rect::new(f.right() - 14, f.bottom() - 14, 14, 14);
    if grip.contains(x, y) {
        return Some(10);
    }
    if !f.grow(EDGE_OUT).contains(x, y) || inner.contains(x, y) {
        return None;
    }
    // a small window keeps something between its corners
    let (cx, cy) = (CORNER.min(f.w / 3), CORNER.min(f.h / 3));
    let (l, r) = (x < f.x + EDGE_IN, x >= f.right() - EDGE_IN);
    let (t, b) = (y < f.y + EDGE_IN, y >= f.bottom() - EDGE_IN);
    let side = |near: bool, first: u32, far: bool, last: u32| if near { first } else if far { last } else { 0 };
    let v = side(t || ((l || r) && y < f.y + cy), 1, b || ((l || r) && y >= f.bottom() - cy), 2);
    let h = side(l || ((t || b) && x < f.x + cx), 4, r || ((t || b) && x >= f.right() - cx), 8);
    (v | h != 0).then_some(v | h)
}

/// The part of a window at (x, y), framed by Phai or not; its edges when it may be sized (`sizable`).
pub fn part_of(content: Rect, framed: bool, sizable: bool, x: i32, y: i32) -> Option<Part> {
    // the lights before the edge beside them
    let light = framed.then(|| light_at(content, x, y)).flatten();
    if light.is_some() {
        return light;
    }
    if framed && !sizable && at_top(content, x, y) {
        return light_above(content, x);
    }
    if let Some(e) = edge_of(outline(content, framed), x, y).filter(|_| sizable) {
        return Some(Part::Edge(e));
    }
    if framed {
        return part(content, x, y);
    }
    content.contains(x, y).then_some(Part::Content)
}

/// Whether (x, y) is above or beside the lights of a window whose title is at the screen's top.
fn at_top(content: Rect, x: i32, y: i32) -> bool {
    let f = frame(content);
    f.y <= 0 && f.contains(x, y) && y < button(content, 0).bottom() && light_above(content, x).is_some()
}

/// The light whose column x is in, the close light's as far as the corner: the pointer thrown there closes the window.
fn light_above(content: Rect, x: i32) -> Option<Part> {
    if x >= button(content, 0).x - 3 {
        return Some(Part::Close);
    }
    (1..3).find(|&k| (button(content, k).x - 3..button(content, k).right() + 3).contains(&x)).map(|k| LIGHTS[k as usize])
}

/// Whether `x` is over the lights of a maximized window on a screen `w` wide.
pub fn by_lights(w: i32, x: i32) -> bool {
    x >= button(maximized(w, 600), 2).x - 8
}

/// The light at (x, y).
fn light_at(content: Rect, x: i32, y: i32) -> Option<Part> {
    if !frame(content).contains(x, y) {
        return None;
    }
    (0..3).find(|&k| button(content, k).grow(3).contains(x, y)).map(|k| LIGHTS[k as usize])
}

/// What a press on the installer from the CD may reach (the owner, 2026-12-21: "ตอนติดตั้ง ควรเอาปุ่ม close
/// หน้าต่างออก", "คือจะทำอะไรไม่ได้เลย"): its page alone; no lights to close, shrink or enlarge it, no title
/// to drag it by, no grip to size it. It is left only by its own ยกเลิกการติดตั้ง (or ลองใช้ก่อน).
pub fn locked_part(p: Part) -> Option<Part> {
    (p == Part::Content).then_some(Part::Content)
}

/// The part of a window frame at (x, y), its edges left out.
pub fn part(content: Rect, x: i32, y: i32) -> Option<Part> {
    let f = frame(content);
    if !f.grow(2).contains(x, y) {
        return None;
    }
    if let Some(l) = light_at(content, x, y) {
        return Some(l);
    }
    if y < content.y {
        Some(Part::Title)
    } else {
        Some(Part::Content)
    }
}

/// The categories of ทั้งหมด.
pub const CATEGORIES: [&str; 6] = ["อินเทอร์เน็ต", "งานเอกสาร", "รูป เพลง และวิดีโอ", "เครื่องมือ", "โปรแกรม Windows", "ทดลอง"];

/// A program's category (by its command).
pub fn category(cmd: &str) -> usize {
    if let Some(p) = crate::installed::find(cmd) {
        return p.group;
    }
    let c = cmd.split_whitespace().next().unwrap_or("");
    match c {
        // อินเทอร์เน็ต (0) waits for Phai's own web and mail
        "phai-notes" => 1,
        "mpv" | "phai-player" | "phai-view" | "phai-music" | "screenshot" | "record" => 2,
        "wine" | "phai-win" => 4,
        _ if c.starts_with("weston-") => 5,
        _ => 3,
    }
}

/// What the panel lists: every program but the ones its bottom row has (lock, log out) and the
/// installer, which is there only on the CD (trying Phai: the way back to installing).
pub fn listed() -> Vec<usize> {
    listed_for(live())
}

/// [`listed`], from the CD (`live`) or not.
pub fn listed_for(live: bool) -> Vec<usize> {
    listed_among(apps(), live)
}

/// [`listed_for`] of a list: the machine's programs, the services' own left to their panel where there is one (the Server).
pub fn listed_among(list: &[App], live: bool) -> Vec<usize> {
    let panel = list.iter().any(|a| a.cmd == "services");
    (0..list.len()).filter(|&i| !matches!(list[i].cmd, "lock" | "logout" | "programs") && !(panel && is_service(list[i].cmd)) && (list[i].cmd != "setup" || live)).collect()
}

/// Whether `cmd` is a program of the Server's services (each role's own, and จัดการเซิร์ฟเวอร์ over them
/// all): in the panel บริการเซิร์ฟเวอร์, not among the machine's programs.
pub fn is_service(cmd: &str) -> bool {
    cmd == "server-manager" || cmd.starts_with("phai-roles ")
}

/// What the panel บริการเซิร์ฟเวอร์ lists, in the list's order.
pub fn services_among(list: &[App]) -> Vec<usize> {
    (0..list.len()).filter(|&i| is_service(list[i].cmd)).collect()
}

/// Thai date and time: phai-surface's (the words, the Buddhist year), in the machine's zone.
pub use phai_surface::when::{When, DAYS, DAYS_SHORT, MONTHS, MONTHS_SHORT};

/// The time at `secs` (since 1970, UTC) in the machine's time zone, the one chosen when
/// installing ([`zone_offset`]; Thailand's when none can be read).
pub fn when(secs: i64) -> When {
    When::from_unix_in(secs, zone_offset(secs))
}

/// The most a window's content may be on a `w` x `h` screen: below the menu bar and its own
/// title, above the dock, 8 pixels from each side.
pub fn window_room(w: i32, h: i32) -> (i32, i32) {
    ((w - 16).max(1), (h - menubar_h() - title_h() - BOTTOM - 16).max(1))
}

/// The sizes offered, in percent: every one Windows offers (the owner, 2026-12-05: "ใส่ไปให้หมด";
/// desktop/docs/scaling.md). ตามจอ (auto_scale) picks among 100-200.
pub const SCALES: [u16; 9] = [100, 125, 150, 175, 200, 225, 250, 300, 350];

/// Smaller than the screen's own, to choose only (the owner, 2026-12-06: "อยากได้ ย่อเล็กลงมา 90%, 80%
/// ด้วยได้ไหม"): ตามจอ never picks them.
pub const SMALLER: [u16; 2] = [80, 90];

/// Every scale a person may choose, smallest first.
pub fn scale_choices() -> Vec<u16> {
    SMALLER.iter().chain(SCALES.iter()).copied().collect()
}

/// The scale for a screen of `w` x `h` pixels that is `mm_w` millimetres wide: the larger of two.
/// By its pixels per inch: above 170, 200 %; above 130, 150 %; above 110, 125 %; else 100 % (the
/// owner's laptop, 2880 px over 302 mm, 242 ppi, is 200 %, as Windows chose). By its resolution
/// (the owner, 2026-12-05, on QEMU at 2880 x 1600 drawn at 100 %: "มันเล็กเกินไปอ่านไม่ออก มันควรจะ
/// เทียบ ratio"): the largest scale that still leaves 1600 x 900 units, so a fine screen whose size
/// is unknown or wrong (a VM, a projector) is never drawn too small. Never so large that the
/// screen is less than 1024 x 640 units.
pub fn auto_scale(w: u32, h: u32, mm_w: u32) -> u16 {
    if w == 0 || h == 0 {
        return 100;
    }
    let by_ppi = if mm_w == 0 {
        100
    } else {
        let ppi = w as f32 / (mm_w as f32 / 25.4);
        if ppi > 170.0 { 200 } else if ppi > 130.0 { 150 } else if ppi > 110.0 { 125 } else { 100 }
    };
    let by_ratio = SCALES.iter().rev().copied().find(|&p| w * 100 / p as u32 >= 1600 && h * 100 / p as u32 >= 900).unwrap_or(100);
    let want = by_ppi.max(by_ratio);
    SCALES.iter().rev().copied().filter(|&p| p <= want).find(|&p| w * 100 / p as u32 >= 1024 && h * 100 / p as u32 >= 640).unwrap_or(100)
}

/// The time between two frames on a screen that refreshes `hz` times a second (its mode's vrefresh):
/// a frame for each refresh and no more (90 on a 90 Hz screen; the owner, 2026-12-07: "Yes, match
/// 90 Hz"). A screen that does not say (0) or says something odd is taken as 60, kept within 30-240.
pub fn frame_interval(hz: u32) -> std::time::Duration {
    let hz = if hz == 0 { 60 } else { hz.clamp(30, 240) };
    std::time::Duration::from_micros(1_000_000 / hz as u64)
}

/// Whether the screen's flips keep the refresh's time. A real screen's flip is done at its refresh, so two frames
/// in a row are never begun less than half a refresh apart, bar the first after a rest; a virtual one (QEMU's
/// virtio-gpu) says "done" at once, and drawing on its word alone was 240 frames a second on a 60 Hz screen
/// (2026-12-26). Three in a row, and the clock keeps the time from then on.
#[derive(Default, Debug)]
pub struct Pace {
    quick: u8,
}

impl Pace {
    /// A frame was begun, this long after the one before.
    pub fn drew(&mut self, apart: std::time::Duration, hz: u32) {
        if self.quick < 3 {
            self.quick = if apart < frame_interval(hz) / 2 { self.quick + 1 } else { 0 };
        }
    }
    /// The flips do not keep the time: the clock must.
    pub fn by_clock(&self) -> bool {
        self.quick >= 3
    }
}

/// The size asked of a window of `from` when its `edges` (xdg_toplevel's resize_edge) are pulled by `by`:
/// the left and top ones grow it as they go left and up; never below what a window can be used at.
pub fn pulled(edges: u32, from: (i32, i32), by: (i32, i32)) -> (i32, i32) {
    let side = |less: bool, more: bool, size: i32, d: i32| if less { size.saturating_sub(d) } else if more { size.saturating_add(d) } else { size };
    (side(edges & 4 != 0, edges & 8 != 0, from.0, by.0).max(160), side(edges & 1 != 0, edges & 2 != 0, from.1, by.1).max(100))
}

/// The cursor while those edges are pulled.
pub fn edge_cursor(edges: u32) -> &'static str {
    match edges {
        5 | 10 => "nwse-resize",
        6 | 9 => "nesw-resize",
        4 | 8 => "ew-resize",
        1 | 2 => "ns-resize",
        _ => "nwse-resize",
    }
}

/// How long until programs waiting for a frame callback are answered when nothing is drawn (`waits`:
/// one waits; `since`: the last answer). A program may ask with a commit that changes nothing
/// (wl_surface.frame: Firefox paces itself so); answered only with a drawing, it stood still on a
/// quiet screen until the mouse moved or the clock changed. A refresh apart; a second while the
/// screen is dark, so nobody animates for no one and nobody hangs.
pub fn frames_due_in(waits: bool, since: std::time::Duration, hz: u32, dark: bool) -> Option<std::time::Duration> {
    let apart = if dark { std::time::Duration::from_secs(1) } else { frame_interval(hz) };
    waits.then(|| apart.saturating_sub(since))
}

/// What the display's loop knows as it goes to wait ([`rest_ms`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct Rest {
    /// The screen is off: nothing is drawn, whatever waits to be.
    pub dark: bool,
    /// Something waits to be drawn.
    pub wants: bool,
    /// The shutdown sound plays: the machine stops as it ends.
    pub goodbye: bool,
    /// What moves by itself (the login page's wind, ประสิทธิภาพ's graphs): how long until its next frame.
    pub wind: Option<std::time::Duration>,
    pub flips: bool,
    pub flip_pending: bool,
    pub by_clock: bool,
    pub interval: std::time::Duration,
    pub since_draw: std::time::Duration,
}

/// How long the display's loop may sleep when nothing comes to it, in milliseconds. **Dark, never less than 20**: with the screen off
/// the lock page still waited to be drawn, so the loop went round without a rest: 3 hours of processor in 2 (the Dell, 2026-12-29).
pub fn rest_ms(r: &Rest) -> i32 {
    match (r.wants && !r.dark, r.flips) {
        (false, _) if r.goodbye => 20,
        (false, _) if r.dark => 250,
        // the login page's wind: woken for its next frame (or to see whether its grove is made)
        (false, _) => r.wind.map_or(250, |w| w.as_millis().min(250) as i32),
        // waiting for the flip's event (two refreshes at most: then the clock's way)
        (true, true) if r.flip_pending => (r.interval * 2).as_millis() as i32,
        (true, true) if !r.by_clock => 0,
        (true, _) => r.interval.saturating_sub(r.since_draw).as_millis() as i32,
    }
}

/// The answers on a `phai-ask` connection, a line each (phai-ui's `OwnerAnswer` reads them): the
/// request is not done (the window cancelled or closed, another request in its place, a request
/// not known); the password was right and it runs as root; then, when that ends, how.
pub const ASK_NO: &str = "no";
pub const ASK_YES: &str = "yes";
pub const ASK_DONE: &str = "done";
pub const ASK_FAILED: &str = "failed";

/// A request from a program of the session (phai-app's `ask_owner`, the `phai-ask` socket): what
/// to run as root after the owner's password. Only these; anything else is refused. The program
/// keeps its connection open and is answered on it ([`ASK_NO`]...); one that closes it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnerAsk {
    /// ไฟล์ at a folder, as the machine's keeper.
    Files(String),
    /// สมุดจด at a file, with a draft of what was typed (a file the person owns), if any.
    Notes(String, Option<String>),
    /// A folder shared (or no longer) by the Server's file sharing.
    Share(String),
    Unshare(String),
    /// A font file installed for everyone on the machine (ฟอนต์, phai-font-manager --for-all).
    Font(String),
    /// A family of the fonts installed for everyone taken out (phai-font-manager --remove-for-all).
    Unfont(String),
}

impl OwnerAsk {
    /// One line of the socket: fields apart by tabs. A path must be absolute, without `..`, at most
    /// 4096 bytes, with no control character (the line is split at tabs and its end).
    pub fn parse(line: &str) -> Option<OwnerAsk> {
        let mut f = line.trim_end_matches(['\n', '\r']).split('\t');
        let (kind, path) = (f.next()?, f.next()?);
        let ok = |p: &str| p.starts_with('/') && p.len() <= 4096 && !p.chars().any(|c| c.is_control()) && !p.split('/').any(|s| s == "..");
        if !ok(path) {
            return None;
        }
        let extra = f.next();
        if f.next().is_some() {
            return None;
        }
        Some(match (kind, extra) {
            ("files", None) => OwnerAsk::Files(path.into()),
            ("notes", None) => OwnerAsk::Notes(path.into(), None),
            ("notes", Some(d)) if ok(d) => OwnerAsk::Notes(path.into(), Some(d.into())),
            ("share", None) => OwnerAsk::Share(path.into()),
            ("unshare", None) => OwnerAsk::Unshare(path.into()),
            ("font", None) => OwnerAsk::Font(path.into()),
            // the folder it is taken out of, then the family's name (as a font menu has it)
            ("unfont", Some(family)) if path == phai_font::install::MACHINE && !family.trim().is_empty() && family.chars().count() <= 128 => OwnerAsk::Unfont(family.trim().into()),
            _ => return None,
        })
    }

    /// What the owner's window says, and what runs as root. The window names the whole path, so
    /// a program cannot ask for /etc/shadow while the owner reads only "shadow" (the audit's 13);
    /// a path too long for its one line keeps where it starts and the file's own name
    /// ([`short_path`]).
    pub fn plan(&self) -> (String, Vec<String>) {
        let name = |p: &str| short_path(p, 44);
        match self {
            OwnerAsk::Files(p) => (format!("เปิด {} ในฐานะผู้ดูแลเครื่อง", name(p)), vec!["phai-files".into(), p.clone()]),
            OwnerAsk::Notes(p, d) => {
                let mut v = vec!["phai-notes".into(), p.clone()];
                if let Some(d) = d {
                    v.extend(["--draft".into(), d.clone()]);
                }
                (format!("แก้ {} ไฟล์ของระบบ", name(p)), v)
            }
            OwnerAsk::Share(p) => (format!("แชร์โฟลเดอร์ {}", name(p)), vec!["phai-files".into(), "--share".into(), p.clone()]),
            OwnerAsk::Unshare(p) => (format!("เลิกแชร์โฟลเดอร์ {}", name(p)), vec!["phai-files".into(), "--unshare".into(), p.clone()]),
            // the file's own name is what people know (the folder is theirs); short, so the line fits
            OwnerAsk::Font(p) => (format!("ติดตั้งฟอนต์ {} ให้ทุกคน", short_words(p.rsplit('/').next().unwrap_or(p), 26)), vec!["phai-font-manager".into(), "--for-all".into(), p.clone()]),
            OwnerAsk::Unfont(f) => (format!("เอาฟอนต์ {} ออกจากเครื่อง", short_words(f, 26)), vec!["phai-font-manager".into(), "--remove-for-all".into(), f.clone()]),
        }
    }

    /// Only the one thing asked is done as the owner (sharing, a font), not a program opened that
    /// can then do anything (ไฟล์ and สมุดจด as the machine's keeper).
    pub fn only(&self) -> bool {
        !matches!(self, OwnerAsk::Files(_) | OwnerAsk::Notes(..))
    }
}

/// A request on `phai-ask` for the desktop's own question about starting the machine again
/// (ศูนย์โปรแกรม's button after an update). The program only brings the question up; the person answers it.
pub fn restart_asked(line: &str) -> bool {
    line.trim_end_matches(['\n', '\r']) == "restart"
}

/// A request on `phai-ask` to open a program (ศูนย์โปรแกรม's เปิด): `open`, a tab, its name as the
/// desktop's lists have it. Only a program this edition has: nothing with arguments of the asker's,
/// and not the desktop's own actions (a program cannot lock, log out, or call the admin's terminal).
pub fn open_asked(line: &str, server: bool) -> Option<&'static str> {
    let cmd = line.trim_end_matches(['\n', '\r']).strip_prefix("open\t")?;
    let action = matches!(cmd, "programs" | "services" | "lock" | "logout" | "screenshot" | "record" | "setup" | "admin-terminal");
    apps_for(server).iter().find(|a| a.cmd == cmd && !action).map(|a| a.cmd)
}

/// `s` in at most `max` letters: whole when it fits, else its start and end with "…" between.
pub fn short_words(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        return s.to_string();
    }
    let head = (max.max(3) - 1) / 2;
    let tail = max.max(3) - 1 - head;
    format!("{}…{}", chars[..head].iter().collect::<String>(), chars[chars.len() - tail..].iter().collect::<String>())
}

/// `path` in at most `max` letters for a line people read: whole when it fits, else its first
/// folders and its last parts with "…" between (`/home/rung/…/งาน/รายงาน.txt`), the start and
/// the file's own name always shown, since they say where and what it is.
pub fn short_path(path: &str, max: usize) -> String {
    let len = |s: &str| s.chars().count();
    if len(path) <= max {
        return path.to_string();
    }
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let last = parts.last().copied().unwrap_or("");
    for (head, tail) in [(2, 2), (1, 2), (2, 1), (1, 1)] {
        if parts.len() > head + tail {
            let s = format!("/{}/…/{}", parts[..head].join("/"), parts[parts.len() - tail..].join("/"));
            if len(&s) <= max {
                return s;
            }
        }
    }
    // the file's name alone is too long: its start and end, under the first folder
    let first = if parts.len() > 1 { format!("/{}/…/", parts[0]) } else { "/".to_string() };
    let room = max.saturating_sub(len(&first) + 1).max(8);
    let chars: Vec<char> = last.chars().collect();
    if chars.len() <= room {
        return format!("{first}{last}");
    }
    let (a, b) = (room / 2, room - room / 2);
    format!("{first}{}…{}", chars[..a].iter().collect::<String>(), chars[chars.len() - b..].iter().collect::<String>())
}

/// Running from the CD to install (its packages are there, nothing installed yet).
pub fn live_cd() -> bool {
    phai_sys::medium::live()
}

/// The scale while installing (the owner, 2026-12-05: "หน้าจอความกว้างน่าจะสัก 800 ก็พอตอนติดตั้งนะ",
/// "ทำทั้งสองข้อเลย"): the largest that leaves at least 800 x 600 units, so the installer fills a
/// large screen and is still drawn at its pixels (1920 x 1080: 175 %; 2880 x 1800: 300 %).
pub fn install_scale(w: u32, h: u32) -> u16 {
    SCALES.iter().rev().copied().find(|&p| w * 100 / p as u32 >= 800 && h * 100 / p as u32 >= 600).unwrap_or(100)
}

/// The scale phai-display and phai-splash start at: from the CD, [`install_scale`]; else the one
/// chosen in แผงควบคุม, else [`auto_scale`] from the screen's millimetres.
pub fn start_scale(live: bool, chosen: Option<u16>, w: u32, h: u32, mm_w: u32) -> u16 {
    if live {
        install_scale(w, h)
    } else {
        chosen.unwrap_or_else(|| auto_scale(w, h, mm_w))
    }
}

/// A size as people read it: 820 KB, 1.2 MB, 3.4 GB.
pub fn size_words(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b < K * K {
        format!("{} KB", ((b / K).round() as u64).max(1))
    } else if b < K * K * K {
        format!("{:.1} MB", b / K / K)
    } else {
        format!("{:.1} GB", b / K / K / K)
    }
}

/// A day in Thai with the Buddhist year: 5 ธ.ค. 2569.
pub fn day_words(unix: i64) -> String {
    when(unix).day_words()
}

/// The second line of a program on แผงควบคุม's programs page, as Windows' Installed apps has
/// it: the version, who makes it and the day, whichever are known (its size stands at the row's right).
pub fn program_line(kind: &str, version: &str, maker: &str, day: Option<i64>) -> String {
    let mut v: Vec<String> = Vec::new();
    if !version.is_empty() {
        v.push(format!("รุ่น {version}"));
    }
    if !maker.is_empty() {
        v.push(maker.to_string());
    }
    if let Some(d) = day.filter(|&d| d > 0) {
        v.push(day_words(d));
    }
    if !kind.is_empty() {
        v.insert(0, kind.to_string());
    }
    v.join(" · ")
}

/// A screenshot's file name: ภาพหน้าจอ and the time, in the Thai year (Buddhist Era).
pub fn shot_name(unix: i64) -> String {
    let w = when(unix);
    format!("ภาพหน้าจอ {}-{:02}-{:02} {:02}.{:02}.{:02}.png", w.year_be(), w.month + 1, w.day, w.hour, w.minute, unix.rem_euclid(60))
}


/// The machine's offset from UTC at `unix`: /etc/localtime (TZif) read again at most once a
/// minute of the clock, so a zone changed while running shows within a minute; +7 without one.
pub fn zone_offset(unix: i64) -> i32 {
    static ZONE: std::sync::Mutex<(i64, Option<Vec<u8>>)> = std::sync::Mutex::new((i64::MIN, None));
    let minute = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64 / 60).unwrap_or(0);
    let mut z = ZONE.lock().unwrap_or_else(|e| e.into_inner());
    if z.0 != minute {
        // a zone file is a few KB; anything far larger is not one
        z.1 = std::fs::read(phai_sys::tz::LOCALTIME).ok().filter(|b| b.len() < 1 << 20);
        z.0 = minute;
    }
    z.1.as_deref().and_then(|b| phai_sys::tz::offset_at(b, unix)).unwrap_or(7 * 3600)
}

/// Icons as alpha masks, by name.
pub type Icons = std::collections::HashMap<String, (Vec<u8>, usize, usize)>;

/// Everything the desktop draws with.
pub struct Look {
    pub regular: Vec<Font>,
    pub bold: Vec<Font>,
    pub cache: Cache,
    /// Glyphs of the bold fonts (their own cache: font numbers repeat between the two lists).
    pub cache_bold: Cache,
    pub icons: Icons,
    /// Shared with the band painters' looks ([`Look::worker`]): made once per screen size.
    pub wallpaper: std::sync::Arc<Vec<u32>>,
    pub frosted: std::sync::Arc<Vec<u32>>,
    /// What is behind the glass that lies over windows, kept between redraws ([`crate::behind`]).
    pub behind: crate::behind::Behind,
    /// The frost of glass over a window, this painter's, kept from one step of a redraw to the next.
    pub sheet: Option<std::sync::Arc<Vec<u32>>>,
    /// Program icons in colour, drawn once per size: (name, px).
    pub apps: HashMap<(String, i32), (Vec<u32>, usize, usize)>,
    /// Lines already shaped: (text, size, bold).
    pub layouts: HashMap<(String, u32, bool), (Vec<Placed>, f32)>,
    /// Thai words, for line breaks in text boxes (made when first wanted).
    pub words: Option<phai_font::shape::Words>,
    /// Physical pixels per logical unit (the Canvas's scale): text is shaped and drawn at
    /// `size x scale`, icons are drawn at `px x scale`.
    pub scale: f32,
    /// Fonts drawn by their family's name ([`phai_surface::Painter::text_face`]: a font menu's
    /// rows each in its own face), found among the installed fonts when first asked.
    pub faces: Faces,
}

/// The installed fonts drawn by name: each family read once when first drawn, then kept; bounded
/// (at most [`Faces::MAX_FONTS`] kept and [`Faces::MAX_BYTES`] of files, else all let go and read
/// again as asked; a file larger than [`Faces::MAX_FILE`] is not read), so a long session that
/// scrolls through every font of the machine does not keep growing.
#[derive(Default)]
pub struct Faces {
    /// The installed families ([`phai_font::system::installed`]), listed the first time a face is asked.
    list: Option<Vec<phai_font::system::FontName>>,
    /// By lower-case name: the font and its glyphs, or None when there is no such font (asked once).
    fonts: HashMap<String, Option<(Font, Cache)>>,
    bytes: usize,
    /// Lines already shaped in a face: (face, text, size).
    layouts: HashMap<(String, String, u32), (Vec<Placed>, f32)>,
    /// Every installed face of every family ([`phai_font::system::installed_faces`]), listed the
    /// first time a document's run asks for one.
    face_list: Option<Vec<phai_font::system::FaceName>>,
    /// A document's runs' faces by (lower-case family, bold, italic): None when the family is not
    /// installed (asked once).
    runs: HashMap<(String, bool, bool), Option<RunFont>>,
    /// Runs already shaped: (family, bold, italic, text, size).
    run_layouts: HashMap<(String, bool, bool, String, u32), (Vec<Placed>, f32)>,
    /// [`phai_font::private::generation`] when the runs' faces were last looked for.
    private_generation: u64,
    /// No free font stands in for a missing one (to measure what the stand-ins give).
    no_stand_ins: bool,
    /// When the fonts folders were last looked at, and their [`phai_font::system::stamp`] then: a
    /// font installed or taken out (ฟอนต์, phai-font-manager) is drawn at once, no restart.
    looked: Option<(std::time::Instant, u64)>,
    /// The lists were given (tests, [`Faces::with_list`]): never read again from the machine.
    given: bool,
}

/// The face a document's run is drawn in: the file found for its family, bold and italic, and
/// what is made up because the family lacks it (a family with no italic face is leaned, one with
/// no bold face made heavier, as Word does), with its glyphs.
pub struct RunFont {
    font: Font,
    cache: Cache,
    fake_bold: bool,
    fake_italic: bool,
    /// A free font standing in for a missing one (phai_font::substitute): drawn this many times the
    /// size asked (1 for the family itself), its lines as tall as the missing font's (`line`), and
    /// the stand-in's family (`stands_in`).
    scale: f32,
    line: Option<phai_font::LineMetrics>,
    stands_in: Option<&'static str>,
}

impl Faces {
    pub const MAX_FONTS: usize = 48;
    pub const MAX_BYTES: usize = 256 << 20;
    pub const MAX_FILE: u64 = 64 << 20;

    /// The fonts folders looked at, at most once a second ([`phai_font::system::stamp`]): when a
    /// font was put in or taken out since, the lists and every face read are let go, to be read
    /// again as they are next asked for.
    fn fresh(&mut self) {
        if self.given || self.looked.is_some_and(|(t, _)| t.elapsed() < std::time::Duration::from_secs(1)) {
            return;
        }
        let now = phai_font::system::stamp();
        let before = self.looked.map(|(_, s)| s);
        self.looked = Some((std::time::Instant::now(), now));
        if before.is_some_and(|b| b != now) {
            (self.list, self.face_list) = (None, None);
            self.fonts.clear();
            self.layouts.clear();
            self.runs.clear();
            self.run_layouts.clear();
            self.bytes = 0;
        }
    }

    /// The face named `name` read (once), from the installed ones, else from the faces a program
    /// gave ([`phai_font::private`]: a font file looked at before it is installed): true when
    /// there is one.
    fn load(&mut self, name: &str) -> bool {
        self.fresh();
        // a face given since: the names not found before looked for again
        let generation = phai_font::private::generation();
        if generation != self.private_generation {
            self.private_generation = generation;
            self.fonts.retain(|_, f| f.is_some());
            self.runs.retain(|_, f| f.is_some());
            self.run_layouts.clear();
        }
        let key = name.trim().to_lowercase();
        if let Some(f) = self.fonts.get(&key) {
            return f.is_some();
        }
        if self.fonts.len() >= Faces::MAX_FONTS || self.bytes >= Faces::MAX_BYTES {
            self.fonts.clear();
            self.layouts.clear();
            self.bytes = 0;
        }
        let list = self.list.get_or_insert_with(phai_font::system::installed);
        let font = phai_font::system::find(list, name)
            .filter(|f| std::fs::metadata(&f.path).is_ok_and(|m| m.len() <= Faces::MAX_FILE))
            .and_then(|f| std::fs::read(&f.path).ok().and_then(|d| Font::parse_index(d, f.index).ok()))
            .or_else(|| {
                let private = phai_font::private::faces();
                let f = phai_font::system::find_face(&private, name, false, false)?;
                Font::parse(phai_font::private::data(&f.path)?.to_vec()).ok()
            });
        self.bytes += font.as_ref().map_or(0, |f| f.data().len());
        let found = font.is_some();
        self.fonts.insert(key, font.map(|f| (f, Cache::default())));
        found
    }

    /// The list of installed fonts given rather than read from the machine (tests, a Desktop
    /// that knows its own fonts).
    pub fn with_list(list: Vec<phai_font::system::FontName>) -> Faces {
        Faces { list: Some(list), given: true, ..Default::default() }
    }

    /// The list of installed faces given rather than read from the machine (tests, a Desktop that
    /// knows its own fonts).
    pub fn with_faces(faces: Vec<phai_font::system::FaceName>) -> Faces {
        Faces { face_list: Some(faces), given: true, ..Default::default() }
    }

    /// The same, with no stand-in for a missing font (a missing family drawn in the regular fonts,
    /// as before phai_font::substitute): to measure what the stand-ins give.
    pub fn without_stand_ins(mut self) -> Faces {
        self.no_stand_ins = true;
        self
    }

    /// The face of family `name` nearest to `bold` and `italic` read (once): true when the family
    /// is installed. Bounded as [`Faces::load`] is.
    fn load_run(&mut self, name: &str, bold: bool, italic: bool) -> bool {
        self.fresh();
        // a font given since (a document's own, a program's: phai_font::private): the families not
        // found before, and lines shaped in their stand-ins, looked for again
        let generation = phai_font::private::generation();
        if generation != self.private_generation {
            self.private_generation = generation;
            self.runs.retain(|_, f| f.is_some());
            self.run_layouts.clear();
        }
        let key = (name.trim().to_lowercase(), bold, italic);
        if let Some(f) = self.runs.get(&key) {
            return f.is_some();
        }
        if self.fonts.len() + self.runs.len() >= Faces::MAX_FONTS || self.bytes >= Faces::MAX_BYTES {
            self.fonts.clear();
            self.layouts.clear();
            self.runs.clear();
            self.run_layouts.clear();
            self.bytes = 0;
        }
        let list = self.face_list.get_or_insert_with(phai_font::system::installed_faces);
        // installed first (as Word does), else a font the program or the document gave
        let found = phai_font::system::find_face(list, name, bold, italic)
            .filter(|f| std::fs::metadata(&f.path).is_ok_and(|m| m.len() <= Faces::MAX_FILE))
            .and_then(|f| std::fs::read(&f.path).ok().and_then(|d| Font::parse_index(d, f.index).ok()).map(|font| (font, f.weight, f.italic)))
            .or_else(|| {
                let private = phai_font::private::faces();
                let f = phai_font::system::find_face(&private, name, bold, italic)?;
                let data = phai_font::private::data(&f.path)?;
                Font::parse(data.to_vec()).ok().map(|font| (font, f.weight, f.italic))
            });
        let mut run = found.map(|(font, weight, slanted)| RunFont { font, cache: Cache::default(), fake_bold: bold && weight < 600, fake_italic: italic && !slanted, scale: 1.0, line: None, stands_in: None });
        if run.is_none() && !self.no_stand_ins {
            // missing here (Microsoft's Cordia New on a machine without it): the free font nearest
            // in width, at the size that makes it as wide, in the missing font's line height
            let private = phai_font::private::faces();
            let find = |fam: &str| phai_font::system::find_face(list, fam, bold, italic).filter(|f| !f.family.is_empty()).or_else(|| phai_font::system::find_face(&private, fam, bold, italic));
            if let Some((c, line)) = phai_font::substitute::stand_in(name, |fam| find(fam).is_some()) {
                let face = find(c.family);
                let font = face.and_then(|f| match phai_font::private::data(&f.path) {
                    Some(d) => Font::parse(d.to_vec()).ok(),
                    None => std::fs::metadata(&f.path).ok().filter(|m| m.len() <= Faces::MAX_FILE).and_then(|_| std::fs::read(&f.path).ok()).and_then(|d| Font::parse_index(d, f.index).ok()),
                });
                if let (Some(font), Some(f)) = (font, face) {
                    run = Some(RunFont { font, cache: Cache::default(), fake_bold: bold && f.weight < 600, fake_italic: italic && !f.italic, scale: c.scale, line: Some(line), stands_in: Some(c.family) });
                }
            }
        }
        self.bytes += run.as_ref().map_or(0, |r| r.font.data().len());
        let ok = run.is_some();
        self.runs.insert(key, run);
        ok
    }
}

impl Look {
    /// A look for another thread that draws a band of the same screen: the same fonts (parsed
    /// again from their bytes), icons, wallpaper and glass; caches of its own.
    pub fn worker(&self) -> Look {
        let again = |v: &[Font]| v.iter().filter_map(|f| Font::parse(f.data().to_vec()).ok()).collect();
        Look { behind: Default::default(), sheet: None, regular: again(&self.regular), bold: again(&self.bold), cache: Default::default(), cache_bold: Default::default(), icons: self.icons.clone(), wallpaper: self.wallpaper.clone(), frosted: self.frosted.clone(), apps: self.apps.clone(), layouts: Default::default(), words: None, scale: self.scale, faces: Default::default() }
    }
}

/// The bands a redraw of `clip` is cut into, one per painter: rows of equal height, top to bottom.
pub fn bands(clip: Rect, n: usize) -> Vec<Rect> {
    let n = (n.max(1) as i32).min(clip.h.max(1));
    (0..n).map(|k| {
        let y0 = clip.y + clip.h * k / n;
        let y1 = clip.y + clip.h * (k + 1) / n;
        Rect::new(clip.x, y0, clip.w, y1 - y0)
    }).collect()
}

/// Draws `s` within `c.clip` on several cores (HANDOFF 2026-12-05: a full redraw took 48 ms at
/// 1080p on one core): this thread draws the top band into `c`, each worker the whole scene
/// clipped to its own band on a canvas of its own, whose band is then copied into `c`. Every
/// painter draws the same scene, so the picture is the one [`draw`] makes.
pub fn draw_bands(c: &mut Canvas, look: &mut Look, workers: &mut Vec<(Look, Canvas)>, s: &Scene) {
    let clip = c.clip;
    let parts = bands(clip, workers.len() + 1);
    for ((wl, wc), band) in workers.iter_mut().zip(parts.iter().skip(1)) {
        if (wc.w, wc.h, wc.scale) != (c.w, c.h, c.scale) {
            *wc = Canvas::scaled(c.w, c.h, c.scale);
        }
        wc.clip = *band;
        // a new screen size made a new wallpaper
        if !std::sync::Arc::ptr_eq(&wl.wallpaper, &look.wallpaper) {
            (wl.wallpaper, wl.frosted) = (look.wallpaper.clone(), look.frosted.clone());
        }
    }
    draw_steps(c, look, workers, &parts, s);
    c.clip = clip;
    for ((_, wc), band) in workers.iter_mut().zip(parts.iter().skip(1)) {
        let b = c.visible(*band);
        for y in b.y..b.bottom() {
            let a = y as usize * c.w + b.x as usize;
            c.px[a..a + b.w as usize].copy_from_slice(&wc.px[a..a + b.w as usize]);
        }
        // its canvas stays for the next frame: made anew each time, every page of it was a fault, the kernel's work half of a moving
        // window's on the Dell (2026-12-28). `rest` gives it back when nothing large is drawn.
    }
}

/// The painters' canvases given back, when nothing large has been drawn for a while: each is the whole screen but only its band is
/// written, and kept for good the bands come to cover all of it, a screen's memory for each core (the owner, 2026-12-15: phai-display
/// at most 64 MiB).
pub fn rest(workers: &mut [(Look, Canvas)]) {
    for (_, c) in workers {
        *c = Canvas::scaled(0, 0, c.scale);
    }
}

/// An open window, for the dock.
pub struct Task<'a> {
    pub title: &'a str,
    /// In front (has the keyboard).
    pub active: bool,
    pub owner: Owner,
    /// Down in the dock: its tab is drawn fainter.
    pub minimized: bool,
}

/// A window's subsurfaces and popups (a popup with its shadow), each its buffer into its place in units.
fn draw_extras(c: &mut Canvas, extras: &[(&[u32], usize, usize, i32, i32, bool, (usize, usize))]) {
    for &(epx, ew, eh, ex, ey, popup, (uw, uh)) in extras {
        let r = Rect::new(ex, ey, uw as i32, uh as i32);
        if popup {
            c.shadow(r, 6.0, 14.0, 4, 0.45);
        }
        c.picture_into(epx, ew, Rect::new(0, 0, ew as i32, eh as i32), r, 0.0);
    }
}

pub struct Scene<'a> {
    /// The pointer's picture (Phai's cursor set, or a program's own); None: the drawn arrow.
    pub cursor: Option<&'a crate::cursor::Cursor>,
    pub windows: Vec<WinView<'a>>,
    /// The open windows for the dock, in the order they were opened.
    pub tasks: Vec<Task<'a>>,
    /// A dock tile carried: its program and the pointer (dock::live_held).
    pub dock_held: Option<(String, i32, i32)>,
    /// The name of the program in front, for the menu bar.
    pub app: &'a str,
    /// Running from the CD (the installer's icon shows).
    pub live: bool,
    /// The desktop icons' size in pixels.
    pub icon_px: i32,
    /// The water-drop springs: how far each thing under the pointer has swelled.
    pub springs: Option<&'a crate::spring::Springs>,
    /// The program panel, open: the form's state (programs.phf; [`crate::programs`]).
    pub programs: Option<&'a phai_surface::Live>,
    /// The right-click menu: its rows (words, icon, can be chosen) and where it was opened.
    pub ctx: Option<(&'a [(String, &'static str, bool)], (i32, i32))>,
    /// The person's name, for the program panel's bottom row.
    pub person: &'a str,
    pub thai: bool,
    /// Caps Lock on: a line under the A of the language indicator (blueprint 2.7).
    pub caps: bool,
    pub when: When,
    pub pointer: (i32, i32),
    pub hover: Option<(usize, Part)>,
    pub toast: Option<&'a str>,
    /// The steps that did not start at this boot (phai-init's list), shown in a card until closed.
    pub notice: Option<&'a [String]>,
    /// A new version of Phai OS, said until answered (update_card.phf).
    pub update: Option<&'a crate::update_card::News>,
    /// ปิดเครื่องตอนนี้ไหม (power_ask.phf), over everything until answered.
    pub power_ask: Option<&'a crate::power_ask::Ask>,
    /// The security page, Ctrl+Alt+Delete (secure.phf): over everything but the grove.
    pub secure: Option<&'a crate::secure::Page>,
    /// Windows fading in or out where they stand, or with the genie chosen, pouring to or from
    /// their dock tile: the picture, its size, the window's place, the tile (None: fading), the
    /// step from 0 (the window) to 1 (gone).
    pub ghosts: Vec<Ghost<'a>>,
    /// The sound's volume and whether it is muted; None: no sound output (nothing is drawn).
    pub volume: Option<(u8, bool)>,
    /// The machine's battery; None: none (a desktop computer), nothing is drawn.
    pub battery: Option<phai_sys::Battery>,
    /// Drives the person plugged in and Phai mounted (the menu bar shows a button to take them off).
    pub drives: usize,
    /// The login page (at boot) or the lock screen: drawn alone over the wallpaper.
    pub login: Option<&'a Login>,
    /// การตั้งค่าด่วน, open (crate::quick).
    pub quick: Option<&'a crate::quick::Quick>,
    /// The bell's panel, open (crate::bell), and now, by which it says วันนี้ and เมื่อวาน.
    pub bell: Option<(&'a crate::bell::Bell, i64)>,
    /// Something in it is unread.
    pub unread: bool,
    /// Alt+Tab: each window's card (its picture made small, title and icon), and the one chosen
    /// (switcher.phf, crate::switcher).
    pub switcher: Option<(&'a [crate::switcher::Card<'a>], usize)>,
    /// Snap: the whole place a window dragged to an edge would take ([`zone_outer`]).
    pub snap_target: Option<Rect>,
    /// The Phai menu open (topbar.phf's menu `start`, crate::phai_menu).
    pub phai_menu: Option<&'a phai_surface::menu::Menu>,
    /// The window in front is full screen (a film): the menu bar and the dock are not drawn.
    pub full_screen: bool,
}

/// The login page and the lock screen (docs/blueprint.md: phai-shell's "หน้า login ... ล็อกจอ"):
/// whose machine, what they typed (in memory only until it is checked), what is wrong.
#[derive(Debug, Clone, Default)]
pub struct Login {
    pub who: String,
    pub password: String,
    pub note: String,
    /// true: the screen was locked (not the first login of this boot).
    pub locked: bool,
    /// Everyone who can log in on this machine: (login name, the name people read). With more
    /// than one, the page shows them all under the card; `who` is the one chosen.
    pub people: Vec<(String, String)>,
    pub chosen: usize,
    /// The password shown as typed (its eye pressed), for a key pressed by mistake.
    pub show: bool,
    /// The office's Server, when this machine joined one (docs/directory.md step 3): the page
    /// offers [`OTHER`] too, a person of the office who never signed in here.
    pub office: Option<String>,
    pub step: Step,
    /// The office login being typed ([`Step::Name`]), then the one signing in.
    pub typed: String,
    /// An admin of a server with no second key yet sets it up here, before getting in: setup.rs's two pages, in a window
    /// of their own in the middle, in the card's place.
    pub phone: Option<Box<Setup>>,
    /// The code being typed ([`Step::Code`]).
    pub code: String,
    /// While a new password is set: the one that signed in, and the new one typed first.
    pub old: String,
    pub first: String,
    /// The Server is being asked: Enter waits, the note says so.
    pub busy: bool,
    /// The curtain is down: the time and the date over the grove, nothing to type in until a key
    /// or a press lifts it (the owner, 2026-12-10, as Windows' lock screen).
    pub curtain: bool,
    /// The kernel's name ("": none), said by a picture or a test; None: asked of the machine.
    pub kernel: Option<&'static str>,
    /// The power key's menu open (login.phf's menu `power`, above the key).
    pub power_menu: Option<phai_surface::menu::Menu>,
    /// The machine has Wi-Fi: its key is there; its card while it is open.
    pub wifi_here: bool,
    pub wifi: Option<crate::login_wifi::Card>,
    /// เปลี่ยนรหัสผ่าน from Ctrl+Alt+Delete: the person's old password, then the new one twice; Escape
    /// goes back to the desktop. Only the person whose session it is, never anyone else.
    pub changing: bool,
}

/// What the field takes now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Password,
    /// An office login name (a-z, 0-9, '.', '_', '-').
    Name,
    /// A new password (the account must change it), then the same again.
    New,
    Again,
    /// The password was right: the phone's code, or a recovery code from the paper (phai-second).
    Code,
}

/// The login page's entry for "someone of the office" (no login name of its own).
pub const OTHER: &str = "";
pub const OTHER_SHOWN: &str = "คนอื่นในออฟฟิศ";
/// Its name on a machine in no office: anyone with an account here, typed by name (the owner,
/// 2026-12-13: "น่าจะมี login ที่ไม่ใช่ ผู้ใช้คนนี้ ด้วย ใส่ชื่อ และ password อื่น").
pub const OTHER_LOCAL: &str = "ผู้ใช้อื่น";

impl Login {
    /// The login page for these people, the one named `first` chosen (the last to log in).
    pub fn of(people: Vec<(String, String)>, first: &str) -> Login {
        let chosen = people.iter().position(|(n, _)| n == first).unwrap_or(0);
        let who = people.get(chosen).map(|p| p.1.clone()).unwrap_or_default();
        Login { who, people, chosen, ..Default::default() }
    }

    /// The page of a machine in `server`'s office: [`OTHER`] last; chosen if no one else is there.
    pub fn with_office(self, server: &str) -> Login {
        self.with_other(Some(server))
    }

    /// The page with [`OTHER`] last, someone typed by name and password: of the office `office`
    /// (then a local account of that name first), or of this machine; chosen if no one else is there.
    pub fn with_other(mut self, office: Option<&str>) -> Login {
        self.office = office.map(str::to_string);
        self.people.retain(|p| p.0 != OTHER);
        self.people.push((OTHER.into(), if office.is_some() { OTHER_SHOWN } else { OTHER_LOCAL }.into()));
        if self.people.len() == 1 {
            self.choose(0);
        }
        self
    }

    /// Another person chosen: what was typed is forgotten.
    pub fn choose(&mut self, i: usize) {
        if let Some(p) = self.people.get(i) {
            self.chosen = i;
            self.who = p.1.clone();
            self.step = if p.0 == OTHER { Step::Name } else { Step::Password };
            self.password.clear();
            self.typed.clear();
            self.code.clear();
            self.old.clear();
            self.first.clear();
            self.note.clear();
        }
    }

    /// The login name of the one chosen (for [`OTHER`], what was typed).
    pub fn chosen_name(&self) -> Option<&str> {
        match self.people.get(self.chosen) {
            Some(p) if p.0 == OTHER => Some(self.typed.as_str()).filter(|t| !t.is_empty()),
            Some(p) => Some(p.0.as_str()),
            None => None,
        }
    }

    /// A letter typed into the field, as the step takes it. False: refused (a name is a-z).
    pub fn type_char(&mut self, c: char) -> bool {
        if self.busy {
            return false;
        }
        if self.step == Step::Name {
            let c = c.to_ascii_lowercase();
            if !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) || self.typed.len() >= 32 {
                self.note = "ชื่อเข้าระบบเป็นอักษรอังกฤษ a-z 0-9 (กด ~ เพื่อสลับภาษา)".into();
                return false;
            }
            self.typed.push(c);
        } else if self.step == Step::Code {
            // digits, or a recovery code's letters as the paper has them
            if !(c.is_ascii_alphanumeric() || matches!(c, '-' | ' ')) {
                self.note = if phai_surface::words::language() == "en" { "Digits and English letters only (~ switches)" } else { "พิมพ์เป็นตัวเลขหรืออักษรอังกฤษ (กด ~ เพื่อสลับภาษา)" }.into();
                return false;
            }
            if self.code.len() < 12 {
                self.code.push(c.to_ascii_uppercase());
            }
        } else if self.password.chars().count() < 128 {
            self.password.push(c);
        }
        self.note.clear();
        true
    }

    /// Backspace: one letter of the name, or one whole Thai letter of the password.
    pub fn back(&mut self) {
        if self.step == Step::Name {
            self.typed.pop();
        } else if self.step == Step::Code {
            self.code.pop();
        } else {
            let stops = phai_font::shape::caret_stops(&self.password);
            let cut = stops.iter().rev().nth(1).copied().unwrap_or(0);
            self.password.truncate(cut);
        }
    }

    /// Enter on the name: the password next. False when there is no name yet.
    pub fn name_done(&mut self) -> bool {
        if self.typed.is_empty() {
            self.note = "พิมพ์ชื่อเข้าระบบก่อน".into();
            return false;
        }
        self.step = Step::Password;
        self.who = self.typed.clone();
        self.note.clear();
        true
    }

    /// The password was right, and the phone's code is asked before anyone is let in.
    pub fn must_code(&mut self) {
        self.password.clear();
        self.code.clear();
        self.note.clear();
        self.show = false;
        self.step = Step::Code;
    }

    /// Away from the code: the password from the start.
    pub fn code_left(&mut self) {
        if self.step == Step::Code {
            self.code.clear();
            self.step = Step::Password;
        }
    }

    /// The account must set a new password: `old` signed in, the field takes the new one.
    pub fn must_change(&mut self, old: String) {
        self.old = old;
        self.first.clear();
        self.password.clear();
        self.step = Step::New;
        self.note.clear();
    }

    /// Enter on a new password: the first time kept, the second compared. Some(new) when both
    /// match and it is long enough.
    pub fn new_done(&mut self) -> Option<String> {
        let typed = std::mem::take(&mut self.password);
        match self.step {
            Step::New if typed.chars().count() < 8 => {
                self.note = "รหัสผ่านใหม่ต้องยาวอย่างน้อย 8 ตัว".into();
                None
            }
            Step::New => {
                self.first = typed;
                self.step = Step::Again;
                self.note.clear();
                None
            }
            Step::Again if typed != self.first => {
                self.first.clear();
                self.step = Step::New;
                self.note = "สองครั้งไม่ตรงกัน ตั้งรหัสผ่านใหม่อีกครั้ง".into();
                None
            }
            Step::Again => Some(typed),
            _ => None,
        }
    }

    /// The line under the person's name: what the field wants now.
    pub fn asks(&self) -> String {
        let office = self.office.as_deref().unwrap_or("");
        match self.step {
            Step::Name if office.is_empty() => "พิมพ์ชื่อเข้าระบบ".into(),
            Step::Name => format!("พิมพ์ชื่อเข้าระบบของออฟฟิศ {office}"),
            // on the lock screen another than the one who locked it: their programs will end
            Step::Code if phai_surface::words::language() == "en" => "The 6 digits on your phone, or a recovery code".into(),
            Step::Code => "พิมพ์เลข 6 หลักจากมือถือ หรือรหัสกู้คืน".into(),
            Step::Password if self.changing => "เปลี่ยนรหัสผ่าน: ใส่รหัสผ่านเดิมก่อน".into(),
            Step::New if self.changing => "ตั้งรหัสผ่านใหม่ อย่างน้อย 8 ตัว".into(),
            Step::Password if self.locked && self.chosen > 0 => format!("ใส่รหัสผ่าน · โปรแกรมที่เปิดอยู่ของ {} จะถูกปิด", self.people.first().map(|p| p.1.as_str()).unwrap_or("")),
            Step::New => "บัญชีนี้ต้องตั้งรหัสผ่านใหม่ก่อนใช้ (อย่างน้อย 8 ตัว)".into(),
            Step::Again => "พิมพ์รหัสผ่านใหม่อีกครั้ง".into(),
            Step::Password if self.locked => "ล็อกอยู่ ใส่รหัสผ่านเพื่อกลับไปทำงานต่อ".into(),
            Step::Password => "ใส่รหัสผ่านเพื่อเข้าใช้".into(),
        }
    }

    /// Whether the page shows the people to choose from (on the lock screen too: the one who locked
    /// it first, then [`OTHER`], someone else typed by name).
    pub fn choosing(&self) -> bool {
        self.people.len() > 1
    }

    /// The one chosen is [`OTHER`] (typed by name).
    pub fn other(&self) -> bool {
        self.people.get(self.chosen).is_some_and(|p| p.0 == OTHER)
    }
}

impl Look {
    /// A line shaped once and kept.
    fn shaped(&mut self, s: &str, size: f32, bold: bool) -> &(Vec<Placed>, f32) {
        let key = (s.to_string(), size.to_bits(), bold);
        if !self.layouts.contains_key(&key) {
            if self.layouts.len() > 4000 {
                self.layouts.clear();
            }
            let fonts: Vec<&Font> = if bold { self.bold.iter().collect() } else { self.regular.iter().collect() };
            // a tab has no glyph and would show as a box (seen in a title from สมุดจด): four
            // spaces; other control characters are left out, never drawn as boxes
            let plain: String;
            let s = if s.chars().any(|c| c.is_control()) {
                plain = s.chars().filter(|&c| c == '\t' || !c.is_control()).collect::<String>().replace('\t', "    ");
                plain.as_str()
            } else {
                s
            };
            let l = layout(&fonts, s, size);
            self.layouts.insert(key.clone(), l);
        }
        &self.layouts[&key]
    }

    /// A line's width in logical units.
    pub fn width(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        let sc = self.scale;
        self.shaped(s, size * text_k() * sc, bold).1 / sc
    }

    /// A line shaped in the face `face` (letters it lacks from the regular fonts, so Thai always
    /// shows); None when there is no such face (then the regular fonts draw it).
    fn shaped_face(&mut self, face: &str, s: &str, size: f32) -> Option<(Vec<Placed>, f32)> {
        if !self.faces.load(face) {
            return None;
        }
        let key = (face.trim().to_lowercase(), s.to_string(), size.to_bits());
        if let Some(l) = self.faces.layouts.get(&key) {
            return Some(l.clone());
        }
        if self.faces.layouts.len() > 2000 {
            self.faces.layouts.clear();
        }
        let Some(Some((f, _))) = self.faces.fonts.get(&key.0) else { return None };
        let fonts: Vec<&Font> = std::iter::once(f).chain(self.regular.iter()).collect();
        let plain: String = s.chars().filter(|&c| c == '\t' || !c.is_control()).collect::<String>().replace('\t', "    ");
        let l = layout(&fonts, &plain, size);
        self.faces.layouts.insert(key, l.clone());
        Some(l)
    }

    /// A line's width in the face `face`, in logical units (the regular fonts' when there is none).
    pub fn width_face(&mut self, face: &str, s: &str, size: f32, bold: bool) -> f32 {
        let sc = self.scale;
        if bold {
            return self.width(s, size, bold);
        }
        match self.shaped_face(face, s, size * text_k() * sc) {
            Some((_, w)) => w / sc,
            None => self.width(s, size, bold),
        }
    }
}

impl Look {
    /// A document's run shaped at the physical size `px` in its face (letters it lacks from the
    /// regular fonts, so Thai always shows); in the regular fonts when it names none or its
    /// family is not installed. The glyphs, the width, and what is made up (bold, italic).
    fn shaped_run(&mut self, face: Option<&str>, s: &str, px: f32, bold: bool, italic: bool) -> (Vec<Placed>, f32, bool, bool) {
        let plain: String;
        let s = if s.chars().any(|c| c.is_control()) {
            plain = s.chars().filter(|&c| c == '\t' || !c.is_control()).collect::<String>().replace('\t', "    ");
            plain.as_str()
        } else {
            s
        };
        if let Some(name) = face.filter(|n| self.faces.load_run(n, bold, italic)) {
            let key = (name.trim().to_lowercase(), bold, italic, s.to_string(), px.to_bits());
            let Some(Some(run)) = self.faces.runs.get(&(key.0.clone(), bold, italic)) else { return (Vec::new(), 0.0, false, false) };
            let (fb, fi, scale) = (run.fake_bold, run.fake_italic, run.scale);
            if let Some((g, w)) = self.faces.run_layouts.get(&key) {
                return (g.clone(), *w, fb, fi);
            }
            if self.faces.run_layouts.len() > 4000 {
                self.faces.run_layouts.clear();
            }
            // letters the face lacks (Thai in Times New Roman) come from the desktop's fonts: its bold
            // ones for a bold run, or a bold Thai header in a Latin face is drawn regular (ใบไผ่,
            // phai-office's session, 2026-12-08)
            let fallback = if bold { &self.bold } else { &self.regular };
            let fonts: Vec<&Font> = std::iter::once(&run.font).chain(fallback.iter()).collect();
            let (g, w) = layout(&fonts, s, px * scale);
            self.faces.run_layouts.insert(key, (g.clone(), w));
            return (g, w, fb, fi);
        }
        let (g, w) = self.shaped(s, px, bold).clone();
        (g, w, false, italic)
    }

    /// A document's run as [`text_run`] draws it, for a program that draws it elsewhere (ใบไผ่'s
    /// PDF: the same glyphs embedded): its glyphs shaped at `px` (each glyph's `font` a place in the
    /// fonts given back), its width, whether bold and italic are made up, the fonts (the face's,
    /// then the desktop's fallbacks it was shaped with), and the size they were shaped at over `px`
    /// (a stand-in's scale, 1 for the face itself). Control characters are left out and a tab
    /// is four spaces, as on the screen: `s` should have none for the clusters to be its offsets.
    #[allow(clippy::type_complexity)]
    pub fn run_glyphs(&mut self, face: Option<&str>, s: &str, px: f32, bold: bool, italic: bool) -> (Vec<Placed>, f32, bool, bool, Vec<&Font>, f32) {
        let (glyphs, w, fake_bold, fake_italic) = self.shaped_run(face, s, px, bold, italic);
        let key = face.map(|n| (n.trim().to_lowercase(), bold, italic));
        let Look { regular, bold: heavy, faces, .. } = self;
        let (fonts, scale): (Vec<&Font>, f32) = match key.and_then(|k| faces.runs.get(&k)) {
            Some(Some(run)) => (std::iter::once(&run.font).chain(if bold { heavy.iter() } else { regular.iter() }).collect(), run.scale),
            _ => (if bold { heavy.iter().collect() } else { regular.iter().collect() }, 1.0),
        };
        (glyphs, w, fake_bold, fake_italic, fonts, scale)
    }

    /// The free font standing in for `face` when it is missing here (phai_font::substitute), for
    /// a font box that says which font draws it; `None` when the face is there or has no stand-in.
    pub fn stand_in_for(&mut self, face: &str, bold: bool, italic: bool) -> Option<&'static str> {
        if !self.faces.load_run(face, bold, italic) {
            return None;
        }
        self.faces.runs.get(&(face.trim().to_lowercase(), bold, italic))?.as_ref()?.stands_in
    }

    /// A document's run's width in logical units (exact: the desktop's text size does not change it).
    pub fn width_run(&mut self, face: Option<&str>, s: &str, size: f32, bold: bool, italic: bool) -> f32 {
        let sc = self.scale;
        self.shaped_run(face, s, size * sc, bold, italic).1 / sc
    }

    /// The room a line of the run's face takes at `size` logical units ([`Font::line_metrics`]:
    /// as Word sets a line of single spacing); the regular font's when it names none or is not installed.
    pub fn metrics_run(&mut self, face: Option<&str>, size: f32, bold: bool, italic: bool) -> phai_surface::RunMetrics {
        let m = match face.filter(|n| self.faces.load_run(n, bold, italic)) {
            Some(name) => match self.faces.runs.get(&(name.trim().to_lowercase(), bold, italic)) {
                Some(Some(run)) => run.line.unwrap_or_else(|| run.font.line_metrics()),
                _ => Default::default(),
            },
            None => self.regular.first().map(|f| f.line_metrics()).unwrap_or_default(),
        };
        phai_surface::RunMetrics { ascent: m.ascent * size, descent: m.descent * size, gap: m.gap * size }
    }
}

/// A document's run drawn at its exact size (the desktop's text size does not change it), in its
/// face, leaned or made heavier where the face is not ([`Look::shaped_run`]).
#[allow(clippy::too_many_arguments)]
fn text_run(c: &mut Canvas, look: &mut Look, face: Option<&str>, s: &str, size: f32, x: i32, y: i32, color: (u8, u8, u8), bold: bool, italic: bool) -> f32 {
    let sc = look.scale;
    let px = size * sc;
    let (glyphs, w, fake_bold, fake_italic) = look.shaped_run(face, s, px, bold, italic);
    let (x, y) = c.phys_at(x, y);
    let key = face.map(|n| (n.trim().to_lowercase(), bold, italic));
    let Look { regular, bold: heavy, cache, cache_bold, faces, .. } = look;
    match key.and_then(|k| faces.runs.get_mut(&k)) {
        Some(Some(run)) => {
            let RunFont { font, cache, scale, .. } = run;
            // the fonts it was shaped with ([`Look::shaped_run`]): the bold ones after the face for bold
            let fallback = if bold { &*heavy } else { &*regular };
            let fonts: Vec<&Font> = std::iter::once(&*font).chain(fallback.iter()).collect();
            draw_glyphs_styled(c, &glyphs, &fonts, cache, px * *scale, x, y, color, fake_italic, fake_bold);
        }
        _ => {
            let (fonts, cache): (Vec<&Font>, &mut Cache) = if bold { (heavy.iter().collect(), cache_bold) } else { (regular.iter().collect(), cache) };
            draw_glyphs_styled(c, &glyphs, &fonts, cache, px, x, y, color, fake_italic, false);
        }
    }
    w / sc
}

/// A line in the face `face` (bold, or no such face: the regular fonts, as [`text`]).
#[allow(clippy::too_many_arguments)]
fn text_face(c: &mut Canvas, look: &mut Look, face: &str, s: &str, size: f32, x: i32, y: i32, color: (u8, u8, u8), bold: bool) -> f32 {
    let sc = look.scale;
    let px = size * text_k() * sc;
    let shaped = if bold { None } else { look.shaped_face(face, s, px) };
    let Some((glyphs, w)) = shaped else { return text(c, look, s, size, x, y, color, bold) };
    let (x, y) = c.phys_at(x, y);
    let Look { regular, faces, .. } = look;
    let Some(Some((f, cache))) = faces.fonts.get_mut(&face.trim().to_lowercase()) else { return w / sc };
    let fonts: Vec<&Font> = std::iter::once(&*f).chain(regular.iter()).collect();
    draw_glyphs(c, &glyphs, &fonts, cache, px, x, y, color);
    w / sc
}

fn text(c: &mut Canvas, look: &mut Look, s: &str, size: f32, x: i32, y: i32, color: (u8, u8, u8), bold: bool) -> f32 {
    // shaped and drawn at the physical size, from the physical point of (x, y): every glyph's
    // stems on the screen's own pixels (the owner: "font ต่างๆ ชัดเจนที่สุด")
    let sc = look.scale;
    let size = size * text_k() * sc;
    let (x, y) = c.phys_at(x, y);
    let (glyphs, w) = look.shaped(s, size, bold).clone();
    let Look { regular, bold: heavy, cache, cache_bold, .. } = look;
    let (fonts, cache): (Vec<&Font>, &mut Cache) = if bold { (heavy.iter().collect(), cache_bold) } else { (regular.iter().collect(), cache) };
    draw_glyphs(c, &glyphs, &fonts, cache, size, x, y, color);
    w / sc
}

/// Shaped glyphs drawn from the physical point (x, y) at the physical size `size`.
#[allow(clippy::too_many_arguments)]
fn draw_glyphs(c: &mut Canvas, glyphs: &[Placed], fonts: &[&Font], cache: &mut Cache, size: f32, x: i32, y: i32, color: (u8, u8, u8)) {
    draw_glyphs_styled(c, glyphs, fonts, cache, size, x, y, color, false, false);
}

/// The same, leaned as a made-up italic (`slant`) or made heavier as a made-up bold (`heavy`: the
/// glyphs of the first font only, the face that has no bold; the letters it lacks come from bold fonts).
#[allow(clippy::too_many_arguments)]
fn draw_glyphs_styled(c: &mut Canvas, glyphs: &[Placed], fonts: &[&Font], cache: &mut Cache, size: f32, x: i32, y: i32, color: (u8, u8, u8), slant: bool, heavy: bool) {
    // dark words on a light ground: their edges thinned (coverage to the power 1.25), or blended
    // straight they spread and read bold (the owner, 2026-12-04, on Phai Browser's light theme:
    // "toolbar ยัง bold อยู่"); light words on dark glass stay as they were
    let dark = (color.0 as u32 * 299 + color.1 as u32 * 587 + color.2 as u32 * 114) / 1000 < 128;
    for g in glyphs {
        let gy = g.y.round() as i32;
        let (b, xi) = cache.glyph_styled(fonts, g, size, slant, heavy && g.font == 0);
        // outside what may be drawn (a frame drawn again in part): nothing to lay, nothing to thin
        if c.visible_px(Rect::new(x + xi + b.left, y - gy + b.top, b.w as i32, b.h as i32)).is_empty() {
            continue;
        }
        if dark {
            let thin: Vec<u8> = b.cov.iter().map(|&a| THIN[a as usize]).collect();
            c.mask_px(&thin, b.w, b.h, x + xi + b.left, y - gy + b.top, color);
        } else {
            c.mask_px(&b.cov, b.w, b.h, x + xi + b.left, y - gy + b.top, color);
        }
    }
}

/// Coverage thinned for dark words on a light ground: about `255 * (a / 255) ^ 1.25`, worked out
/// once (as `0.5 x + 0.5 x^1.5`, within 0.01 of x^1.25 on 0..1; `powf` is not const). 1.6 was too
/// thin: the menu's words went grey and soft (the owner: "ตัวอักษรไม่ชัดที่เมนู").
static THIN: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let x = i as f64 / 255.0;
        let v = 0.5 * x + 0.5 * x * sqrt(x);
        t[i] = (v * 255.0 + 0.5) as u8;
        i += 1;
    }
    t
};

/// A square root for the table above (const: Newton's steps).
const fn sqrt(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut r = if x > 1.0 { x } else { 1.0 };
    let mut k = 0;
    while k < 30 {
        r = 0.5 * (r + x / r);
        k += 1;
    }
    r
}

/// A program's colour icon at `px` with its top-left at (x, y), and a soft shadow (or an emerald
/// glow when `lit`). False when there is no colour icon of that name.
fn app_icon(c: &mut Canvas, look: &mut Look, name: &str, px: i32, x: i32, y: i32, lit: bool) -> bool {
    // drawn at its physical size, kept by that size
    let px = (px as f32 * look.scale).round() as i32;
    let key = (name.to_string(), px);
    if !look.apps.contains_key(&key) {
        match crate::app_icon(name, px as usize) {
            Some(i) => {
                look.apps.insert(key.clone(), i);
            }
            None => return false,
        }
    }
    let (img, w, h) = &look.apps[&key];
    let alpha: Vec<u8> = img.iter().map(|p| (p >> 24) as u8).collect();
    if lit {
        // the glow round a lit icon: the person's accent (แผงควบคุม › ปรับแต่ง), else emerald
        let glow = phai_surface::look::palette().map_or(EMERALD, |p| (p.accent.r, p.accent.g, p.accent.b));
        for (dx, dy) in [(-2, 0), (2, 0), (0, -2), (0, 2)] {
            let a: Vec<u8> = alpha.iter().map(|v| v / 3).collect();
            c.mask(&a, *w, *h, x + dx, y + dy, glow);
        }
    } else {
        let a: Vec<u8> = alpha.iter().map(|v| v / 2).collect();
        c.mask(&a, *w, *h, x + 1, y + 3, (0, 10, 5));
    }
    c.picture(img, *w, Rect::new(0, 0, *w as i32, *h as i32), x, y, 0.0);
    true
}

fn icon(c: &mut Canvas, look: &Look, name: &str, x: i32, y: i32, color: (u8, u8, u8)) {
    if let Some((a, w, h)) = look.icons.get(name) {
        c.mask(a, *w, *h, x, y, color);
    }
}

thread_local! {
    /// The springs as they are for this frame, so every part of the drawing can swell.
    static SWELL: std::cell::RefCell<std::collections::HashMap<String, f32>> = Default::default();
}

/// How far `key`'s spring has gone (0 at rest).
pub fn sw(key: &str) -> f32 {
    SWELL.with(|m| m.borrow().get(key).copied().unwrap_or(0.0))
}

/// The spring's name of a button at `r` (its place is its name: buttons do not move).
pub fn cap_key(r: Rect) -> String {
    format!("cap{}.{}", r.x, r.y)
}

/// desktop.css, read once: the look of every window's frame (its `window` rules).
fn window_sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(include_str!("desktop.css"), "")).clone()
}

/// Draws the whole scene (inside the canvas's clip).
pub fn draw(c: &mut Canvas, look: &mut Look, s: &Scene) {
    let clip = c.clip;
    draw_steps(c, look, &mut [], &[clip], s);
}

/// Whether a change within `clip`, solid pixels of the picture of window `k`, shows nowhere else: no glass of what is over that
/// window reads there. (What is under it, its own frame's glass with it, never sees its picture.)
pub fn inside(s: &Scene, k: usize, clip: Rect, screen: Rect, scale: f32) -> bool {
    let Some(win) = s.windows.get(k) else { return false };
    if s.login.is_some() || s.secure.is_some() || s.live || !s.ghosts.is_empty() || win.pic.is_none() || clip.is_empty() {
        return false;
    }
    // the picture's rounded lower corners are drawn into what is under them
    let corners = if win.framed { FRAME_R.ceil() as i32 + 1 } else { 0 };
    let r = Rect::new(win.rect.x, win.rect.y, win.rect.w, win.rect.h - corners);
    if clip.intersect(&r) != clip || clip.intersect(&screen) != clip {
        return false;
    }
    let m = crate::behind::logical_margin(scale);
    glass_over(s, screen, scale).iter().all(|n| n.at <= k || n.area.grow(m).intersect(&clip).is_empty())
}

/// The canvas's clip drawn again where [`inside`] says a change of window `k`'s picture is all there is: that picture, and what is
/// over it. The wallpaper, the windows under it and the glass of its frame are not drawn: a film's frame in a large window took
/// 40 ms with them on the Dell (2026-12-28).
pub fn draw_inside(c: &mut Canvas, look: &mut Look, s: &Scene, k: usize) {
    let count = s.windows.len();
    let Some(win) = s.windows.get(k) else { return };
    if let Some((px, pw, src, bsrc)) = win.pic {
        c.picture_into(px, pw, bsrc, Rect::new(win.rect.x, win.rect.y, src.w, src.h), 0.0);
        draw_extras(c, &win.extras);
    }
    if win.framed {
        let lights = [0, 1, 2].map(|n| s.springs.map(|sp| sp.get(&format!("light{k}.{n}"))).unwrap_or(0.0));
        let fr = phai_surface::window::Frame { title: win.title, active: win.active, hovered: s.hover.is_some_and(|(n, _)| n == k), lights, opaque: !win.clear, locked: false, whole: false, corners: Some(corner(frame(win.rect), c.logical().w)) };
        rim(c, look, frame(win.rect), &fr, window_sheet().as_deref());
    }
    let step = DrawStep { begin: false, from: k + 1, to: count + 1, first: vec![], plain: look.frosted.clone() };
    // the bars are drawn by a step that ends the windows: here also when `k` is the last of them
    SWELL.with(|m| *m.borrow_mut() = s.springs.map(|sp| sp.all.iter().map(|(k, v)| (k.clone(), v.pos)).collect()).unwrap_or_default());
    if k + 1 < count {
        draw_step(c, look, s, &step);
    } else if draw_bars(c, look, s) {
        draw_cards(c, look, s);
    }
}

/// The glass of `s` that lies over a window: a window's own (all of it, or its title bar when its
/// program covers the inside), and the cards and menus over the windows.
pub fn glass_over(s: &Scene, screen: Rect, scale: f32) -> Vec<crate::behind::Need> {
    // PHAI_GLASS=wall: the glass over the wallpaper alone, as before 2026-12-22 (to measure one against the other)
    static WALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if s.login.is_some() || s.secure.is_some() || s.live || s.windows.is_empty() || *WALL.get_or_init(|| std::env::var("PHAI_GLASS").is_ok_and(|v| v == "wall")) {
        return vec![];
    }
    let mut below: Vec<Rect> = Vec::with_capacity(s.windows.len());
    let mut needs = Vec::new();
    for (i, win) in s.windows.iter().enumerate() {
        let f = outline(win.rect, win.framed);
        if win.framed {
            let area = if win.pic.is_some() && !win.clear { Rect::new(f.x, f.y, f.w, title_h() + 2) } else { f };
            needs.extend(crate::behind::Need::new(i, 0, area, &below, screen, scale));
        }
        below.push(f);
    }
    let (w, h) = (screen.w, screen.h);
    let notice = s.notice.is_some_and(|f| !f.is_empty());
    let cards = [
        notice.then(|| crate::notice::area(w)),
        s.update.map(|_| crate::update_card::area(w, notice)),
        s.programs.map(|l| crate::programs::area(l, w, h)),
        s.toast.map(|_| Rect::new(0, 0, w, 160)),
        s.snap_target.map(crate::snap::target_in),
        s.switcher.map(|(c, _)| crate::switcher::area(w, h, c.len())),
        s.power_ask.map(|a| crate::power_ask::area_of(w, h, a)),
        // menus with menus of their own, and the panel drawn at its own scale: anywhere
        (s.quick.is_some() || s.bell.is_some() || s.phai_menu.is_some() || s.ctx.is_some()).then_some(screen),
    ];
    for (k, area) in cards.into_iter().enumerate() {
        needs.extend(area.and_then(|a| crate::behind::Need::new(s.windows.len(), k as u8, a, &below, screen, scale)));
    }
    needs
}

/// [`draw`] on this thread (the band `parts[0]`) and each worker's (the next ones), in steps: before
/// glass that lies over a window is drawn, all the bands under it are done, and its frost is made from
/// them ([`crate::behind`]). With no glass over a window it is one step.
fn draw_steps(c: &mut Canvas, look: &mut Look, workers: &mut [(Look, Canvas)], parts: &[Rect], s: &Scene) {
    let clip = parts.iter().fold(Rect::default(), |a, b| a.union(b));
    let needs = look.behind.wanted(glass_over(s, c.logical(), c.scale));
    let mut took = std::time::Duration::ZERO;
    let mut behind = std::mem::take(&mut look.behind);
    behind.keep(&needs);
    let plain = look.frosted.clone();
    let count = s.windows.len();
    let mut from = 0;
    let mut begin = true;
    loop {
        // the glass drawn first in this step, when it lies over something
        let here: Vec<crate::behind::Need> = if begin { vec![] } else { needs.iter().filter(|n| n.at == from).cloned().collect() };
        let first = if here.is_empty() {
            vec![]
        } else {
            let t = std::time::Instant::now();
            for ((_, wc), band) in workers.iter().zip(parts.iter().skip(1)) {
                c.copy_band(wc, *band);
            }
            let panes = behind.panes(&here, &look.wallpaper, c, clip);
            took += t.elapsed();
            panes
        };
        let to = needs.iter().map(|n| n.at).find(|&at| at > from || (begin && at == from)).unwrap_or(count + 1);
        let step = DrawStep { begin, from, to, first, plain: plain.clone() };
        let own = parts.first().copied().unwrap_or_default();
        std::thread::scope(|scope| {
            for (wl, wc) in workers.iter_mut().take(parts.len().saturating_sub(1)) {
                let step = &step;
                scope.spawn(move || draw_step(wc, wl, s, step));
            }
            c.clip = own;
            took += draw_step(c, look, s, &step);
        });
        if to > count {
            break;
        }
        (from, begin) = (to, false);
    }
    c.clip = clip;
    for (wl, _) in workers.iter_mut() {
        wl.sheet = None;
    }
    look.sheet = None;
    behind.took = took;
    look.behind = behind;
}

/// A step of [`draw_steps`]: the ground first (`begin`), then the windows `from..to`, and past the last
/// (`to` over their count) the cards and menus; `first` is what is behind the glass at `from`.
struct DrawStep {
    begin: bool,
    from: usize,
    to: usize,
    first: Vec<crate::behind::Pane>,
    plain: std::sync::Arc<Vec<u32>>,
}

/// Draws `step` within the canvas's clip; answers how long the frost of its glass took to make.
fn draw_step(c: &mut Canvas, look: &mut Look, s: &Scene, step: &DrawStep) -> std::time::Duration {
    SWELL.with(|m| *m.borrow_mut() = s.springs.map(|sp| sp.all.iter().map(|(k, v)| (k.clone(), v.pos)).collect()).unwrap_or_default());
    let mut took = std::time::Duration::ZERO;
    if step.begin && !draw_ground(c, look, s) {
        return took;
    }
    let mut glass = |c: &Canvas, look: &mut Look| {
        if step.first.is_empty() {
            return;
        }
        let t = std::time::Instant::now();
        let mut sheet = look.sheet.take();
        if let Some(f) = crate::behind::frost(&step.first, &look.wallpaper, &step.plain, c, &mut sheet) {
            look.frosted = f;
        }
        look.sheet = sheet;
        took += t.elapsed();
    };
    let count = s.windows.len();
    for i in step.from..step.to.min(count) {
        if i == step.from {
            glass(c, look);
        }
        draw_window(c, look, s, i);
        look.frosted = step.plain.clone();
    }
    // the bar in the step that ends the windows; the cards, the dock and the menus over it
    if step.to >= count && (step.from < count || step.begin) && !draw_bars(c, look, s) {
        return took;
    }
    if step.to > count {
        if step.from == count {
            glass(c, look);
        }
        draw_cards(c, look, s);
        look.frosted = step.plain.clone();
    }
    took
}

/// The wallpaper, and the pages that stand alone on it (the login page, the security page): false when
/// one of those was drawn and nothing more is.
fn draw_ground(c: &mut Canvas, look: &mut Look, s: &Scene) -> bool {
    let (w, h) = (c.logical().w, c.logical().h);
    let wallpaper = look.wallpaper.clone();
    c.copy_from(&wallpaper);
    if let Some(l) = s.login {
        // nothing of the desktop shows, not a window, not a name in the menu bar (login.phf's form);
        // while ปิดเครื่องตอนนี้ไหม is asked, only it over the grove: not the card, the clock or the names
        // under it (the owner, 2026-12-15: the question was drawn over the password's card)
        if let Some(p) = l.phone.as_deref().filter(|_| s.power_ask.is_none()) {
            let r = crate::login::phone_place(w, h);
            let fr = phai_surface::window::Frame { title: p.say("ตั้งรหัสจากมือถือ", "Set up your phone"), active: true, hovered: false, lights: [0.0; 3], opaque: false, locked: true, whole: false, corners: None };
            let css = window_sheet();
            phai_surface::window::draw(&mut Surface { c, look }, to_surface(frame(r)), title_h(), &fr, css.as_deref());
            crate::setup::draw(&mut Surface { c, look }, r, p, None);
        } else if s.power_ask.is_none() {
            crate::login::draw(&mut Surface { c, look }, w, h, l, &s.when, s.thai);
        }
        if let Some(a) = s.power_ask {
            crate::power_ask::draw(&mut Surface { c, look }, w, h, a, std::time::Instant::now(), None);
        }
        // the pointer, on the login page too (it was left out: the mouse worked unseen; the owner,
        // 2026-12-13: "ใช้เมาส์ไม่ได้ ไม่เห็นเม้าส์น่ะ")
        draw_cursor(c, s.cursor, s.pointer.0, s.pointer.1);
        return false;
    }
    // Ctrl+Alt+Delete: the grove dimmed under the page, nothing of the desktop (secure.phf); ปิดเครื่อง
    // asked from it over it
    if let Some(p) = s.secure {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        crate::secure::draw(&mut Surface { c, look }, w, h, p, Some(&springs));
        if let Some(a) = s.power_ask {
            crate::power_ask::draw(&mut Surface { c, look }, w, h, a, std::time::Instant::now(), Some(&springs));
        }
        draw_cursor(c, s.cursor, s.pointer.0, s.pointer.1);
        return false;
    }
    // installing from the CD: the installer alone on the bamboo, no icons, dock or menu
    // the desktop's icons (desktop.phf's list `icons`, hidden as the owner asked: DESK_ICONS_SHOWN)
    // (nor under a full screen, nor on a second one: neither has bars)
    if !s.live && !s.full_screen {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        crate::desktop::draw_icons(&mut Surface { c, look }, &crate::desktop::icons(s.live, s.icon_px), w, h, Some(&springs));
    }
    true
}

/// The scene's window `i`: its frame, then its picture or its built-in page.
fn draw_window(c: &mut Canvas, look: &mut Look, s: &Scene, i: usize) {
    let win = &s.windows[i];
    if !win.framed {
        // the program's own frame: a shadow and its picture, nothing stacked on it
        c.shadow(win.rect, FRAME_R, 22.0, 8, if win.active { 0.55 } else { 0.38 });
        if let Some((px, pw, src, bsrc)) = win.pic {
            c.picture_into(px, pw, bsrc, Rect::new(win.rect.x, win.rect.y, src.w, src.h), 0.0);
            draw_extras(c, &win.extras);
        }
        return;
    }
    // the installer from the CD is locked and fills the screen under the menu bar, no frame: no lights,
    // title or rim (the owner, 2026-12-21: "ตอนติดตั้ง ควรเอาปุ่ม close หน้าต่างออก"; main.rs's `content`
    // gives it the whole screen, its page in the middle: setup.rs, Studio's Live::centred)
    let whole = s.live && win.setup.is_some();
    // its frame: Studio's (phai_surface::window), in desktop.css's look (`window`, `window:focus`)
    let f = if whole { win.rect } else { frame(win.rect) };
    let lights = [0, 1, 2].map(|k| s.springs.map(|sp| sp.get(&format!("light{i}.{k}"))).unwrap_or(0.0));
    let round = corner(f, c.logical().w);
    let fr = phai_surface::window::Frame { title: win.title, active: win.active, hovered: s.hover.is_some_and(|(n, _)| n == i), lights, opaque: win.pic.is_some() && !win.clear, locked: whole, whole, corners: Some(round) };
    let css = window_sheet();
    phai_surface::window::draw(&mut Surface { c, look }, to_surface(f), if whole { 0 } else { title_h() }, &fr, css.as_deref());
    match win.pic {
        Some((px, pw, src, bsrc)) => {
            c.picture_into(px, pw, bsrc, Rect::new(win.rect.x, win.rect.y, src.w, src.h), round);
            draw_extras(c, &win.extras);
        }
        // the installer's page (setup.rs: setup_*.phf's forms), its buttons lit as the pointer lights them
        None if win.setup.is_some() => {
            let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
            crate::setup::draw(&mut Surface { c, look }, win.rect, win.setup.unwrap_or(&Setup::default()), Some(&springs));
        }
        // ไผ่มีอะไรให้: its form (showcase.phf)
        None if win.showcase => crate::showcase::draw(&mut Surface { c, look }, win.rect),
        // เกี่ยวกับเครื่องนี้ (about.phf), its buttons lit as the pointer lights them
        None if win.machine.is_some() => {
            let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
            crate::about::draw(&mut Surface { c, look }, win.rect, win.machine.unwrap_or(&crate::about::Machine::default()), Some(&springs));
        }
        None if win.control.is_some() => draw_control(c, look, win.rect, win.control.unwrap_or(&phai_surface::Live::default())),
        // sudo.phf's form, its buttons lit as the pointer lights them
        None if win.sudo.is_some() => {
            let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
            crate::sudo::draw(&mut Surface { c, look }, win.rect, win.sudo.unwrap_or(&Sudo::default()), Some(&springs));
        }
        None if win.server.is_some() => draw_server(c, look, win.rect, win.server.unwrap_or(&ServerView::default())),
        None => {
            let r = win.rect;
            let mut y = r.y + crate::shell::tx(32);
            // in the person's look: the fixed pale words were not read on a light one
            let t = phai_surface::look::theme(phai_surface::Theme { text: TEXT, dim: DIM, ..phai_surface::Theme::PHAI });
            for (n, l) in win.lines.iter().enumerate() {
                let (size, col, bold) = if n == 0 { (18.0, t.text, true) } else { (13.0, t.dim, false) };
                text(c, look, l, size, r.x + 20, y, col, bold);
                y += crate::shell::tx(if n == 0 { 32 } else { 23 });
            }
        }
    }
    rim(c, look, f, &fr, css.as_deref());
}

/// The rim over a window's edge (phai_surface's), its middle left alone: there is nothing of it there, and looking at each pixel of a
/// large window to find that out took longer than the window's picture.
fn rim(c: &mut Canvas, look: &mut Look, f: Rect, fr: &phai_surface::window::Frame, css: Option<&phai_surface::sheet::Sheet>) {
    let clip = c.clip;
    let e = 24.min(f.w / 2).min(f.h / 2);
    for r in [Rect::new(f.x, f.y, f.w, e), Rect::new(f.x, f.bottom() - e, f.w, e), Rect::new(f.x, f.y + e, e, f.h - 2 * e), Rect::new(f.right() - e, f.y + e, e, f.h - 2 * e)] {
        c.clip = clip.intersect(&r);
        if !c.clip.is_empty() {
            phai_surface::window::draw_over(&mut Surface { c, look }, to_surface(f), fr, css);
        }
    }
    c.clip = clip;
}

/// Over the windows: those on their way out, the menu bar. False when nothing more is drawn (the
/// installer from the CD).
fn draw_bars(c: &mut Canvas, look: &mut Look, s: &Scene) -> bool {
    let (w, h) = (c.logical().w, c.logical().h);
    // windows on their way out, over the others
    draw_ghosts(c, &s.ghosts);
    // the menu bar: the form topbar.phf (ไผ่, the windows as tabs, the drives, the battery, the
    // sound, the language, the clock), drawn by phai-surface on frosted glass
    let bar = crate::topbar::live(&crate::topbar::Status {
        tabs: crate::topbar::tabs(&s.tasks),
        installing: s.live,
        programs_open: s.programs.is_some(),
        thai: s.thai,
        caps: s.caps,
        clock: crate::topbar::clock(&s.when),
        volume: s.volume,
        battery: s.battery,
        drives: s.drives,
        unread: s.unread,
        bell_open: s.bell.is_some(),
    });
    // a full-screen window in front: the menu bar and the dock stand aside
    if !s.full_screen && crate::topbar::up() < menubar_h() {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        phai_surface::draw(&mut Surface { c, look }, &crate::topbar_ui::FORM, to_surface(crate::topbar::area(w)), &bar, Some(&springs));
    }
    if s.live {
        // the menu bar while installing: the mark, the clock and the language, nothing to open
        // a toast (toast.phf), in place
        if let Some(t) = s.toast {
            crate::toast::draw(&mut Surface { c, look }, w, t, 1.0);
        }
        // ปิดเครื่องตอนนี้ไหม, should anything ask it while installing
        if let Some(a) = s.power_ask {
            crate::power_ask::draw(&mut Surface { c, look }, w, h, a, std::time::Instant::now(), None);
        }
        draw_cursor(c, s.cursor, s.pointer.0, s.pointer.1);
        return false;
    }
    true
}

/// The cards, the dock, the menus and the pointer, over everything.
fn draw_cards(c: &mut Canvas, look: &mut Look, s: &Scene) {
    let (w, h) = (c.logical().w, c.logical().h);
    // what did not start at this boot (notice.phf, desktop.css), its button under the pointer lit
    if let Some(f) = s.notice.filter(|f| !f.is_empty()) {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        crate::notice::draw(&mut Surface { c, look }, w, f, Some(&springs));
    }
    if let Some(n) = s.update {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        crate::update_card::draw(&mut Surface { c, look }, w, s.notice.is_some_and(|f| !f.is_empty()), n, Some(&springs));
    }
    // the dock: the form dock.phf, drawn by phai-surface; not while installing (the owner,
    // 2026-12-03: "ตอนติดตั้ง ไม่ควรจะมี icon อะไรพวกนี้")
    if !s.live && !s.full_screen {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        phai_surface::draw(&mut Surface { c, look }, &crate::dock_ui::FORM, to_surface(crate::dock::area(w, h)), &crate::dock::live_held(&s.tasks, s.dock_held.as_ref().map(|(c, x, y)| (c.as_str(), *x, *y)), w, h), Some(&springs));
    }
    // the program panel (Windows 11's Start as the example): the form programs.phf, standing on
    // the dock, drawn by phai-surface's launcher
    if let Some(l) = s.programs {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        phai_surface::draw(&mut Surface { c, look }, &crate::programs_ui::FORM, to_surface(crate::programs::area(l, w, h)), l, Some(&springs));
    }
    // a toast (toast.phf) dropping in from under the menu bar, springing
    if let Some(t) = s.toast {
        let k = if s.springs.is_some() { sw("@toast") } else { 1.0 };
        crate::toast::draw(&mut Surface { c, look }, w, t, k);
    }
    // Snap's target: where a window dragged to an edge will go (snap_target.phf, desktop.css)
    if let Some(o) = s.snap_target {
        let a = crate::snap::target_in(o);
        phai_surface::draw(&mut Surface { c, look }, &crate::snap_target_ui::FORM, to_surface(a), &crate::snap::target_live(), None);
    }
    if let Some(q) = s.quick {
        quick_panel(c, look, q);
    }
    if let Some((b, now)) = s.bell {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        b.draw(&mut Surface { c, look }, w, h, now, s.pointer, Some(&springs));
    }
    // the Phai menu hanging from ไผ่ (topbar.phf's menu `start`, desktop.css), its row under the
    // pointer lit
    if let Some(m) = s.phai_menu {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        crate::phai_menu::draw(&mut Surface { c, look }, m, w, Some(&springs));
    }
    if let Some((cards, chosen)) = s.switcher {
        switcher(c, look, cards, chosen);
    }
    // the right-click menu, over everything
    // the desktop form's menu (desktop.phf), in desktop.css's look
    if let Some((rows, at)) = s.ctx {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        phai_surface::draw_over(&mut Surface { c, look }, &crate::desktop_ui::FORM, to_surface(crate::desktop::area(w, h)), &crate::desktop::live(rows, at), Some(&springs));
    }
    // ปิดเครื่องตอนนี้ไหม (power_ask.phf, desktop.css), over everything, its button under the pointer lit
    if let Some(a) = s.power_ask {
        let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
        crate::power_ask::draw(&mut Surface { c, look }, w, h, a, std::time::Instant::now(), Some(&springs));
    }
    draw_cursor(c, s.cursor, s.pointer.0, s.pointer.1);
}

/// The installer window (ด7), in the same glass: what it shows.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// Not the installer: the two pages of the second key alone (11, 12), on a server's login page, for one of its admins who has
    /// none yet. Done, the page is 0; gone back from, 4.
    pub alone: bool,
    /// The two passwords shown as typed (an eye pressed).
    pub show: bool,
    /// ลองใช้ก่อน is offered (from the CD, the desktop not shown yet).
    pub try_first: bool,
    /// The owner's four steps (2026-12-29): 6 the language, with 8 the time zones opened from it; 9 the network, with 10 a
    /// server's address after it;
    /// 4 the person and the machine's name; 0 the disk, with all that was chosen to look over. Then 1 installing,
    /// 2 done, 3 failed; 5 Phai is already on a disk (the CD left in after installing; after the language).
    pub page: u8,
    /// The disk Phai is already installed on, when the CD finds one.
    pub installed_on: Option<String>,
    /// The installer can put a new system there and keep the people and files (`phai-install look`).
    pub can_keep: bool,
    /// (device, what a person reads).
    pub disks: Vec<(String, String)>,
    pub chosen: Option<usize>,
    /// The first disk shown in the list.
    pub disk_top: usize,
    /// The keyboard is on ล้างดิสก์และติดตั้ง, not in the list of disks.
    pub on_start: bool,
    /// A page opened by แก้ไข from the disk page: going on or back returns there.
    pub summing: bool,
    pub step: String,
    pub done: usize,
    pub total: usize,
    /// The part of the install (phai-install's `[part] p/P NAME`): (p, P), 0 before the first or
    /// from an older phai-install (the line is hidden then); its name as phai-install says it.
    pub part: (usize, usize),
    pub part_name: String,
    /// What apk is doing (its `[pkg]` lines): (n, of, package), of 0 for a package's work after
    /// them all; None when nothing is said (the line is hidden).
    pub doing: Option<(u32, u32, String)>,
    /// `doing` is one of Phai's own programs being copied, not a package of Alpine's
    pub doing_own: bool,
    /// The whole install's share done, by time (phai-install's `[%]` lines: its steps weighed by
    /// how long they take, apk's packages moving within their step); None: done/total.
    pub share: Option<f32>,
    pub error: Vec<String>,
    /// The bar as drawn (0..1), following done/total smoothly, and the time in seconds, for the
    /// liquid's flow (set by phai-display each frame while installing).
    pub fill: f32,
    pub phase: f32,
    /// The person's account (page 4): their name, login name, password twice (in memory only
    /// until the install starts; only its hash is written), the field typed into, what is wrong.
    pub full_name: String,
    pub login: String,
    pub password: String,
    pub again: String,
    /// The machine's name (RFC 1123), as the office will see it: `\NAME` and NAME.local.
    pub machine: String,
    /// The login and the machine's name were typed by the person: no longer filled in from the name.
    pub own_login: bool,
    pub own_machine: bool,
    /// The time zone chosen: an index into [`ZONES`].
    pub zone: usize,
    /// The page of the time zones: what is typed to find one, the one lit, the first row shown.
    pub zone_find: String,
    pub zone_pick: usize,
    pub zone_top: usize,
    /// Each zone's offset from UTC now, in seconds, as the CD's tzdata has it (empty: no times shown), and the
    /// machine's clock (Unix seconds).
    pub zone_offsets: Vec<Option<i32>>,
    pub now: i64,
    /// The network page: Wi-Fi as the login page's card keeps it; the cable (None: no such card in the machine).
    pub wifi: crate::login_wifi::Card,
    pub cable: Option<bool>,
    /// The Wi-Fi network was pressed by the person, not chosen for them.
    pub net_picked: bool,
    /// ต่อแล้วไปต่อ pressed: once joined, the next page comes by itself.
    pub net_going: bool,
    /// The first row shown in the list of networks.
    pub net_top: usize,
    /// The language chosen on the first page: 0 Thai, 1 English (the owner, 2026-12-08: "ภาษาอังกฤษ
    /// ต้องมีมาด้วยเลย เหมือนๆ กับ windows"). The installer speaks it at once; the installed machine
    /// keeps it as `language` in /etc/phai/desktop.conf.
    pub lang: u8,
    /// The Thai keyboard chosen on the first page: 0 Kedmanee, 1 Pattachote (applied at once).
    pub thai_layout: u8,
    pub field: usize,
    pub note: String,
    /// Where each field's caret was left and what is chosen in it (Studio's text box, kept
    /// between keys; `field_text`'s numbers). None: at the end, as a field is first shown.
    pub carets: [Option<Caret>; 13],
    /// A server's page of its address (10).
    pub address: Address,
    /// The second key from the phone (11) and its recovery codes (12).
    pub second: crate::setup_second::Second,
}

/// The address of the server being installed: the card it is on, how that gets it, and what is in the boxes.
#[derive(Debug, Clone, Default)]
pub struct Address {
    /// The card in use, and how a person knows it; empty: the machine is on no network, and the page is not shown.
    pub card: String,
    pub wireless: bool,
    /// From DHCP; else fixed, as a server's should be.
    pub auto: bool,
    /// IP, subnet, gateway, DNS.
    pub boxes: [String; 4],
    pub field: usize,
    /// A person typed in them: what is seen of the network fills them no more.
    pub own: bool,
    /// Being put on the card now.
    pub busy: bool,
    /// The fixed address the card was given here, for the last page.
    pub set: Option<String>,
}

/// A field's caret, its choice and the first byte it shows ([`phai_surface::edit::Edit`]
/// without its words, which stay in [`Setup`]'s own strings).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caret {
    pub at: usize,
    pub anchor: Option<usize>,
    pub top: usize,
}

/// The fields of the person's page, in order.
/// The fields of the person's page, in order: (Thai name, Thai hint, English name, English hint).
pub const PERSON_FIELDS: [(&str, &str, &str, &str); 4] = [
    ("ชื่อ", "ชื่อที่จะแสดง เขียนภาษาไทยได้", "Name", "The name shown; Thai is fine"),
    ("ชื่อเข้าระบบ", "ภาษาอังกฤษตัวเล็ก เช่น somchai", "User name", "Small English letters, e.g. somchai"),
    ("รหัสผ่าน", "อย่างน้อย 4 ตัว", "Password", "At least 4 characters"),
    ("รหัสผ่านอีกครั้ง", "ให้ตรงกับช่องบน", "Password again", "The same as above"),
];

/// The machine's name, the person page's last field: `Setup::field_text`'s field number.
pub const MACHINE_FIELD: usize = 4;
/// What is typed to find a time zone, and the Wi-Fi password: boxes of their own pages.
pub const FIND_FIELD: usize = 5;
pub const PASS_FIELD: usize = 6;
/// The first of the four boxes of a server's address ([`Address::boxes`]).
pub const ADDRESS_FIELD: usize = 7;
/// The phone's 6 digits, and the recovery code typed back.
pub const CODE_FIELD: usize = 11;
pub const TYPED_FIELD: usize = 12;

/// The time zones the installer finds by typing: (tz database name, Thai, English), each a country and its cities as
/// people call them, so either finds it. Thailand's first, its neighbours, the rest of the world by region; UTC last.
/// tzdata is on both CDs.
pub const ZONES: [(&str, &str, &str); 92] = [
    ("Asia/Bangkok", "ประเทศไทย · กรุงเทพฯ", "Thailand · Bangkok"),
    ("Asia/Vientiane", "ลาว · เวียงจันทน์", "Laos · Vientiane"),
    ("Asia/Phnom_Penh", "กัมพูชา · พนมเปญ", "Cambodia · Phnom Penh"),
    ("Asia/Yangon", "เมียนมา · ย่างกุ้ง", "Myanmar · Yangon"),
    ("Asia/Ho_Chi_Minh", "เวียดนาม · โฮจิมินห์ ฮานอย", "Vietnam · Ho Chi Minh City, Hanoi"),
    ("Asia/Kuala_Lumpur", "มาเลเซีย · กัวลาลัมเปอร์", "Malaysia · Kuala Lumpur"),
    ("Asia/Singapore", "สิงคโปร์", "Singapore"),
    ("Asia/Brunei", "บรูไน", "Brunei"),
    ("Asia/Jakarta", "อินโดนีเซีย · จาการ์ตา", "Indonesia · Jakarta"),
    ("Asia/Makassar", "อินโดนีเซีย · บาหลี", "Indonesia · Bali"),
    ("Asia/Manila", "ฟิลิปปินส์ · มะนิลา", "Philippines · Manila"),
    ("Asia/Dili", "ติมอร์-เลสเต · ดิลี", "Timor-Leste · Dili"),
    ("Asia/Shanghai", "จีน · ปักกิ่ง เซี่ยงไฮ้", "China · Beijing, Shanghai"),
    ("Asia/Hong_Kong", "ฮ่องกง", "Hong Kong"),
    ("Asia/Macau", "มาเก๊า", "Macao"),
    ("Asia/Taipei", "ไต้หวัน · ไทเป", "Taiwan · Taipei"),
    ("Asia/Tokyo", "ญี่ปุ่น · โตเกียว โอซากา", "Japan · Tokyo, Osaka"),
    ("Asia/Seoul", "เกาหลีใต้ · โซล", "South Korea · Seoul"),
    ("Asia/Ulaanbaatar", "มองโกเลีย · อูลานบาตอร์", "Mongolia · Ulaanbaatar"),
    ("Asia/Kolkata", "อินเดีย · เดลี มุมไบ", "India · Delhi, Mumbai"),
    ("Asia/Kathmandu", "เนปาล · กาฐมาณฑุ", "Nepal · Kathmandu"),
    ("Asia/Thimphu", "ภูฏาน · ทิมพู", "Bhutan · Thimphu"),
    ("Asia/Dhaka", "บังกลาเทศ · ธากา", "Bangladesh · Dhaka"),
    ("Asia/Colombo", "ศรีลังกา · โคลัมโบ", "Sri Lanka · Colombo"),
    ("Indian/Maldives", "มัลดีฟส์ · มาเล", "Maldives · Male"),
    ("Asia/Karachi", "ปากีสถาน · การาจี", "Pakistan · Karachi"),
    ("Asia/Tashkent", "อุซเบกิสถาน · ทาชเคนต์", "Uzbekistan · Tashkent"),
    ("Asia/Almaty", "คาซัคสถาน · อัลมาตี", "Kazakhstan · Almaty"),
    ("Asia/Tehran", "อิหร่าน · เตหะราน", "Iran · Tehran"),
    ("Asia/Dubai", "สหรัฐอาหรับเอมิเรตส์ · ดูไบ", "United Arab Emirates · Dubai"),
    ("Asia/Muscat", "โอมาน · มัสกัต", "Oman · Muscat"),
    ("Asia/Qatar", "กาตาร์ · โดฮา", "Qatar · Doha"),
    ("Asia/Bahrain", "บาห์เรน · มานามา", "Bahrain · Manama"),
    ("Asia/Kuwait", "คูเวต", "Kuwait"),
    ("Asia/Riyadh", "ซาอุดีอาระเบีย · ริยาด", "Saudi Arabia · Riyadh"),
    ("Asia/Jerusalem", "อิสราเอล · เยรูซาเลม", "Israel · Jerusalem"),
    ("Europe/Istanbul", "ตุรกี · อิสตันบูล", "Turkey · Istanbul"),
    ("Europe/Moscow", "รัสเซีย · มอสโก", "Russia · Moscow"),
    ("Asia/Vladivostok", "รัสเซีย · วลาดิวอสตอก", "Russia · Vladivostok"),
    ("Europe/Kyiv", "ยูเครน · เคียฟ", "Ukraine · Kyiv"),
    ("Europe/Helsinki", "ฟินแลนด์ · เฮลซิงกิ", "Finland · Helsinki"),
    ("Europe/Athens", "กรีซ · เอเธนส์", "Greece · Athens"),
    ("Europe/Bucharest", "โรมาเนีย · บูคาเรสต์", "Romania · Bucharest"),
    ("Europe/London", "สหราชอาณาจักร อังกฤษ · ลอนดอน", "United Kingdom, England · London"),
    ("Europe/Dublin", "ไอร์แลนด์ · ดับลิน", "Ireland · Dublin"),
    ("Europe/Lisbon", "โปรตุเกส · ลิสบอน", "Portugal · Lisbon"),
    ("Europe/Paris", "ฝรั่งเศส · ปารีส", "France · Paris"),
    ("Europe/Berlin", "เยอรมนี · เบอร์ลิน มิวนิก", "Germany · Berlin, Munich"),
    ("Europe/Vienna", "ออสเตรีย · เวียนนา", "Austria · Vienna"),
    ("Europe/Zurich", "สวิตเซอร์แลนด์ · ซูริก", "Switzerland · Zurich"),
    ("Europe/Rome", "อิตาลี · โรม มิลาน", "Italy · Rome, Milan"),
    ("Europe/Madrid", "สเปน · มาดริด บาร์เซโลนา", "Spain · Madrid, Barcelona"),
    ("Europe/Amsterdam", "เนเธอร์แลนด์ · อัมสเตอร์ดัม", "Netherlands · Amsterdam"),
    ("Europe/Brussels", "เบลเยียม · บรัสเซลส์", "Belgium · Brussels"),
    ("Europe/Luxembourg", "ลักเซมเบิร์ก", "Luxembourg"),
    ("Europe/Copenhagen", "เดนมาร์ก · โคเปนเฮเกน", "Denmark · Copenhagen"),
    ("Europe/Stockholm", "สวีเดน · สตอกโฮล์ม", "Sweden · Stockholm"),
    ("Europe/Oslo", "นอร์เวย์ · ออสโล", "Norway · Oslo"),
    ("Atlantic/Reykjavik", "ไอซ์แลนด์ · เรคยาวิก", "Iceland · Reykjavik"),
    ("Europe/Warsaw", "โปแลนด์ · วอร์ซอ", "Poland · Warsaw"),
    ("Europe/Prague", "เช็ก · ปราก", "Czechia · Prague"),
    ("Europe/Budapest", "ฮังการี · บูดาเปสต์", "Hungary · Budapest"),
    ("Africa/Cairo", "อียิปต์ · ไคโร", "Egypt · Cairo"),
    ("Africa/Casablanca", "โมร็อกโก · คาซาบลังกา", "Morocco · Casablanca"),
    ("Africa/Lagos", "ไนจีเรีย · ลากอส", "Nigeria · Lagos"),
    ("Africa/Nairobi", "เคนยา · ไนโรบี", "Kenya · Nairobi"),
    ("Africa/Johannesburg", "แอฟริกาใต้ · โจฮันเนสเบิร์ก", "South Africa · Johannesburg"),
    ("Australia/Perth", "ออสเตรเลีย · เพิร์ท", "Australia · Perth"),
    ("Australia/Darwin", "ออสเตรเลีย · ดาร์วิน", "Australia · Darwin"),
    ("Australia/Adelaide", "ออสเตรเลีย · แอดิเลด", "Australia · Adelaide"),
    ("Australia/Brisbane", "ออสเตรเลีย · บริสเบน", "Australia · Brisbane"),
    ("Australia/Sydney", "ออสเตรเลีย · ซิดนีย์", "Australia · Sydney"),
    ("Australia/Melbourne", "ออสเตรเลีย · เมลเบิร์น", "Australia · Melbourne"),
    ("Pacific/Auckland", "นิวซีแลนด์ · โอ๊คแลนด์", "New Zealand · Auckland"),
    ("Pacific/Fiji", "ฟิจิ · ซูวา", "Fiji · Suva"),
    ("Pacific/Guam", "กวม", "Guam"),
    ("Pacific/Honolulu", "สหรัฐอเมริกา · ฮาวาย", "United States · Hawaii"),
    ("America/Anchorage", "สหรัฐอเมริกา · อะแลสกา", "United States · Alaska"),
    ("America/Los_Angeles", "สหรัฐอเมริกา · ลอสแอนเจลิส ซานฟรานซิสโก", "United States · Los Angeles, San Francisco"),
    ("America/Denver", "สหรัฐอเมริกา · เดนเวอร์", "United States · Denver"),
    ("America/Phoenix", "สหรัฐอเมริกา · ฟีนิกซ์", "United States · Phoenix"),
    ("America/Chicago", "สหรัฐอเมริกา · ชิคาโก ฮิวสตัน", "United States · Chicago, Houston"),
    ("America/New_York", "สหรัฐอเมริกา · นิวยอร์ก วอชิงตัน", "United States · New York, Washington"),
    ("America/Vancouver", "แคนาดา · แวนคูเวอร์", "Canada · Vancouver"),
    ("America/Toronto", "แคนาดา · โทรอนโต", "Canada · Toronto"),
    ("America/Mexico_City", "เม็กซิโก · เม็กซิโกซิตี", "Mexico · Mexico City"),
    ("America/Bogota", "โคลอมเบีย · โบโกตา", "Colombia · Bogota"),
    ("America/Lima", "เปรู · ลิมา", "Peru · Lima"),
    ("America/Santiago", "ชิลี · ซันติอาโก", "Chile · Santiago"),
    ("America/Argentina/Buenos_Aires", "อาร์เจนตินา · บัวโนสไอเรส", "Argentina · Buenos Aires"),
    ("America/Sao_Paulo", "บราซิล · เซาเปาลู รีโอเดจาเนโร", "Brazil · Sao Paulo, Rio de Janeiro"),
    ("UTC", "เวลาสากล (UTC)", "Coordinated Universal Time (UTC)"),
];

impl Setup {
    /// The text of field `i` of the person's page.
    pub fn field_text(&mut self, i: usize) -> &mut String {
        match i {
            0 => &mut self.full_name,
            1 => &mut self.login,
            2 => &mut self.password,
            3 => &mut self.again,
            FIND_FIELD => &mut self.zone_find,
            PASS_FIELD => &mut self.wifi.pass,
            CODE_FIELD => &mut self.second.code,
            TYPED_FIELD => &mut self.second.typed,
            ADDRESS_FIELD.. => &mut self.address.boxes[(i - ADDRESS_FIELD).min(3)],
            _ => &mut self.machine,
        }
    }

    /// The text of field `i`, to read.
    pub fn field_str(&self, i: usize) -> &str {
        match i {
            0 => &self.full_name,
            1 => &self.login,
            2 => &self.password,
            3 => &self.again,
            FIND_FIELD => &self.zone_find,
            PASS_FIELD => &self.wifi.pass,
            CODE_FIELD => &self.second.code,
            TYPED_FIELD => &self.second.typed,
            ADDRESS_FIELD.. => &self.address.boxes[(i - ADDRESS_FIELD).min(3)],
            _ => &self.machine,
        }
    }

    /// The words in the language chosen: Thai `th` or English `en`.
    pub fn say(&self, th: &'static str, en: &'static str) -> &'static str {
        if self.lang == 1 {
            en
        } else {
            th
        }
    }

    /// What is wrong with the person's page, in the language chosen, with the field to go back
    /// to; None: ready.
    pub fn person_problem(&self) -> Option<(usize, &'static str)> {
        // the same checks and words as the Server's install page for phones (phai_install::answers)
        phai_install::answers::person_problem(&self.full_name, &self.login, &self.password, &self.again).map(|(field, th, en)| (field, self.say(th, en)))
    }

    /// What is wrong with the machine's name, in the language chosen; None: ready.
    pub fn machine_problem(&self) -> Option<&'static str> {
        phai_install::answers::machine_problem(&self.machine).map(|(th, en)| self.say(th, en))
    }

    /// Lets go of the password (after its hash is made, or when the install starts over).
    pub fn forget_password(&mut self) {
        self.password = String::new();
        self.again = String::new();
    }
}

/// What a click in the installer means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ctl {
    /// A disk of the list.
    Disk(usize),
    /// ล้างดิสก์และติดตั้ง.
    Start,
    Restart,
    Again,
    /// Phai is already installed: install again over it anyway.
    Reinstall,
    /// The system alone is new: the people and files on the disk stay.
    Keep,
    /// On to the next page.
    Next,
    /// ลองใช้ก่อน: try Phai from the CD before installing; the desktop comes.
    Try,
    /// To the page before: nothing is changed on the machine until Start.
    Back,
    /// แก้ไข in the disk page's summary: 0 the language and the time, 1 the network, 2 the person.
    Edit(u8),
    /// A field of the person's page, or the box of its own page ([`FIND_FIELD`], [`PASS_FIELD`], [`ADDRESS_FIELD`] and on).
    Field(usize),
    /// The eye in a password field: what is typed shown or hidden.
    Eye,
    /// The first page's language: 0 Thai, 1 English.
    Lang(u8),
    /// The first page's Thai keyboard: 0 Kedmanee, 1 Pattachote.
    Layout(u8),
    /// The first page's เปลี่ยน beside the time: the page of the time zones.
    Zones,
    /// A time zone of the list, by its place in [`ZONES`].
    Zone(usize),
    /// ใช้เวลานี้.
    UseZone,
    /// A row of the network page: 0 the cable when the machine has one, then the Wi-Fi networks.
    Net(usize),
    /// ต่อแล้วไปต่อ.
    Join,
    /// ข้าม: on with no network.
    Skip,
    /// เปิด Wi-Fi.
    PowerOn,
    /// หาใหม่.
    Scan,
    /// A server's address: from DHCP, or fixed.
    Auto(bool),
}

/// The owner's password, asked by Phai itself before a program runs as root (the person's own
/// programs never do): who is asked, for what, what they typed (in memory only), what is wrong.
#[derive(Debug, Clone, Default)]
pub struct Sudo {
    pub who: String,
    pub what: String,
    pub password: String,
    pub note: String,
    /// The password was right: `password` now takes the phone's code, or a recovery code.
    pub coding: bool,
    /// The password shown as typed (its eye pressed).
    pub show: bool,
    /// `what` is a thing done (ติดตั้งฟอนต์ X, เปลี่ยนชื่อเครื่อง), read after "เพื่อ"; else a program
    /// opened (เทอร์มินัลผู้ดูแล, ผู้ใช้), read after "เพื่อเปิด".
    pub act: bool,
    /// Only that one thing is done as the owner (a font installed, a folder shared), so the window
    /// says so, not that what opens can do anything to the machine.
    pub only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SudoCtl {
    /// The eye in the field: show or hide what is typed.
    Eye,
    Field,
    Cancel,
    Ok,
}

/// จัดการเซิร์ฟเวอร์: which page, what was read, what the last action said.
#[derive(Debug, Clone, Default)]
pub struct ServerView {
    /// This machine's firmware can be asked for its setup at the next start.
    pub bios: bool,
    pub page: usize,
    pub data: crate::server::ServerData,
    /// The data has come at least once.
    pub read: bool,
    pub note: String,
    /// The last minute of the machine's work, for ประสิทธิภาพ.
    pub perf: crate::server::Perf,
    /// How far its graphs have flowed from the last reading but one (0) to the last (1), and the tops of the
    /// network's and the disk's, which follow what is shown little by little ([`ServerView::flow`]).
    pub perf_slide: f32,
    pub perf_tops: [f64; 2],
    /// The service turned off, or the machine taken out of ออฟฟิศ, pressed once (a second press does
    /// it).
    pub confirm: Option<String>,
    /// ชื่อเครื่องและเวลา: the new name typed (Studio's text box, kept between frames) and
    /// whether the keyboard is in it.
    pub name_edit: phai_surface::edit::Edit,
    pub name_focus: bool,
    /// The pages' lists as they were left: the row chosen and the first in view, by the list's id
    /// (their rows are the data's, made again each time; server_manager.rs `live`).
    pub lists: std::collections::HashMap<String, (Option<usize>, usize)>,
}

/// The pages, as Windows Server's Server Manager has them: an overview, adding services, and one
/// page for each part of the machine.
pub const SERVER_PAGES: [(&str, &str); 11] = [
    ("ภาพรวม", "ok"),
    ("ประสิทธิภาพ", "memory"),
    ("เพิ่มบริการ", "add"),
    ("เครือข่าย", "network"),
    ("ชื่อเครื่องและเวลา", "clock"),
    ("ผู้ใช้และ SSH", "user"),
    ("สำรองข้อมูล", "backup"),
    ("อัปเดต", "update"),
    ("พลังงาน", "power"),
    ("ออฟฟิศ", "share"),
    ("แชร์ไฟล์", "folder"),
];

/// The standard services เพิ่มบริการ will turn on, with what each does (each one a page of its own
/// with defaults once it is on).
pub const SERVER_ROLES: [(&str, &str); 7] = [
    ("แชร์ไฟล์", "โฟลเดอร์กลางของออฟฟิศ เปิดจาก Windows, Mac และเดสก์ท็อปไผ่ได้"),
    ("เครื่องพิมพ์กลาง", "ทุกเครื่องในออฟฟิศสั่งพิมพ์ผ่านเครื่องนี้"),
    ("เว็บเซิร์ฟเวอร์", "เว็บไซต์ภายในหรือหน้าเว็บของออฟฟิศ"),
    ("อีเมลของออฟฟิศ", "ทุกคนมีกล่องเมล ชื่อผู้ใช้@โดเมน รับและส่งกันในออฟฟิศ"),
    ("ศูนย์รีโมทไผ่", "ช่างดูแลเครื่องในออฟฟิศด้วยเลข ID ผ่านเครื่องนี้ แม้อยู่คนละเครือข่าย"),
    ("สำรองข้อมูลของเครื่องอื่น", "เครื่องในออฟฟิศสำรองไฟล์มาเก็บที่นี่ทุกคืน"),
    // LibreOffice until Phai's own (the owner, 2026-12-19): phaid's apps.rs
    ("โปรแกรมสำนักงาน", "LibreOffice ใช้ชั่วคราวจนกว่าโปรแกรมของไผ่จะเสร็จ"),
];

/// Each role's name to phaid (`service-on`, `service-off`), in SERVER_ROLES' order.
pub const SERVER_ROLE_NAMES: [&str; 7] = ["files", "print", "web", "mail", "desk", "backup-others", "apps"];

/// Is the role programs put on the machine and taken off (its button says so), not a service?
pub fn role_is_programs(name: &str) -> bool {
    name == "apps"
}

/// What is said when เพิ่มบริการ has turned a role on (`name`, phaid's; `role`, its Thai words).
pub fn role_on_words(name: &str, role: &str) -> String {
    match name {
        "files" => format!("เปิด {role} แล้ว เครื่องในออฟฟิศเห็นเครื่องนี้ในเครือข่าย และเปิดโฟลเดอร์ด้วยชื่อและรหัสผ่านของแต่ละคน"),
        "mail" => format!("เปิด {role} แล้ว ทุกคนในออฟฟิศมีกล่องเมล ตั้งค่าเพิ่มที่ จดหมายไผ่"),
        "web" => format!("เปิด {role} แล้ว เพิ่มเว็บไซต์ได้ที่ เว็บเซิร์ฟเวอร์ไผ่"),
        "desk" => format!("เปิด {role} แล้ว ที่อยู่และรหัสลับสำหรับเครื่องลูกข่ายดูได้ที่ ศูนย์รีโมทไผ่"),
        "print" => format!("เปิด {role} แล้ว เครื่องพิมพ์ที่พบในเครือข่ายพิมพ์ผ่านเครื่องนี้ได้ที่ ipp://ชื่อเครื่อง/printers/…"),
        // it goes on behind (minutes): the row in เพิ่มบริการ says when it is there
        "apps" => "กำลังติดตั้ง LibreOffice ใช้เวลาหลายนาที ปิดหน้านี้ได้".into(),
        _ => format!("เปิด {role} แล้ว"),
    }
}

/// What is asked before เพิ่มบริการ turns a role off (pressed a second time).
pub fn role_off_ask(name: &str, role: &str) -> String {
    match name {
        "mail" => format!("กด ยืนยันปิด เพื่อปิด {role} จะรับและส่งเมลไม่ได้ เมลที่มีอยู่ยังเก็บไว้"),
        "web" => format!("กด ยืนยันปิด เพื่อปิด {role} เว็บไซต์ของออฟฟิศจะเปิดไม่ได้"),
        "print" => format!("กด ยืนยันปิด เพื่อปิด {role} งานที่รอพิมพ์ยังเก็บไว้ พิมพ์ต่อเมื่อเปิดอีกครั้ง"),
        "desk" => format!("กด ยืนยันปิด เพื่อปิด {role} ช่างที่กำลังดูแลเครื่องผ่านเครื่องนี้จะหลุด"),
        "apps" => "กด ยืนยันถอน เพื่อถอน LibreOffice ไฟล์งานยังอยู่ครบ".into(),
        _ => format!("กด ยืนยันปิด เพื่อปิด {role} คนที่เปิดไฟล์อยู่จะหลุด"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SrvCtl {
    Page(usize),
    Role(usize),
    BackupNow,
    Restart,
    Shutdown,
    /// A restart that stops at the machine's own setup (phai_install::efi::setup_next).
    Bios,
    /// ออฟฟิศ: a new PIN, the PIN closed, the machine in row i removed (pressed twice).
    PinNew,
    PinCancel,
    Remove(usize),
    /// A role's own program (`phai-roles dhcp`), opened as root after the owner's password.
    Open(&'static str),
    /// ชื่อเครื่องและเวลา: the machine renamed to the name typed (phaid's set-hostname), after
    /// the owner's password.
    Rename,
}

pub const SERVER_W: i32 = 860;
pub const SERVER_H: i32 = 540;

/// phai-display's canvas, Thai text and icons, lent to a form from Phai Studio (phai-surface).
pub struct Surface<'a> {
    pub c: &'a mut Canvas,
    pub look: &'a mut Look,
}

/// A tip's words by the place `near` ([`crate::tips`]), inside `screen`.
pub fn draw_tip(c: &mut Canvas, look: &mut Look, words: &str, near: Rect, screen: Rect) {
    let theme = phai_surface::Live { css: crate::topbar_ui::sheet(), ..phai_surface::Live::default() }.theme;
    phai_surface::menu::draw_tip(&mut Surface { c, look }, words, to_surface(near), to_surface(screen), &theme);
}

/// Where a tip by `near` may be drawn.
pub fn tip_area(near: Rect, screen: Rect) -> Rect {
    Rect::new(near.x - 500, near.y - 110, near.w + 1000, near.h + 220).intersect(&screen)
}

/// A rectangle as phai-surface has them.
pub fn to_surface(r: Rect) -> phai_surface::Rect {
    phai_surface::Rect::new(r.x, r.y, r.w, r.h)
}

fn from_surface(r: phai_surface::Rect) -> Rect {
    Rect::new(r.x, r.y, r.w, r.h)
}

impl phai_surface::Painter for Surface<'_> {
    fn fill(&mut self, r: phai_surface::Rect, color: u32) {
        self.c.fill(from_surface(r), color);
    }
    fn clear(&mut self, r: phai_surface::Rect) {
        self.c.clear(from_surface(r));
    }
    /// Draws only inside `r` (within the clip already in force, a redraw's band), until None
    /// gives that clip back.
    fn clip(&mut self, r: Option<phai_surface::Rect>) {
        match r {
            Some(r) => {
                let outer = *self.c.outer_clip.get_or_insert(self.c.clip);
                self.c.clip = from_surface(r).intersect(&outer);
            }
            None => {
                if let Some(o) = self.c.outer_clip.take() {
                    self.c.clip = o;
                }
            }
        }
    }
    fn round(&mut self, r: phai_surface::Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
        self.c.round(from_surface(r), radius, paint);
    }
    fn glass(&mut self, r: phai_surface::Rect, radius: f32, dark: f32, glow: f32) {
        self.c.glass(from_surface(r), radius, &self.look.frosted, dark, glow);
    }
    /// The canvas's own frost (the right-click menu, as it was before it was a form's).
    fn frost(&mut self, r: phai_surface::Rect, radius: f32, dark: f32) {
        if radius <= 0.5 {
            self.c.frost(from_surface(r), &self.look.frosted, dark);
        } else {
            self.c.frost_round(from_surface(r), radius, &self.look.frosted, dark);
        }
    }
    fn water(&mut self, r: phai_surface::Rect, radius: f32, tint: (u8, u8, u8), tint_a: f32) {
        self.c.water(from_surface(r), radius, tint, tint_a);
    }
    fn text(&mut self, s: &str, size: f32, x: i32, baseline: i32, color: (u8, u8, u8), bold: bool) -> f32 {
        text(self.c, self.look, s, size, x, baseline, color, bold)
    }
    fn width(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        self.look.width(s, size, bold)
    }
    fn text_face(&mut self, face: &str, s: &str, size: f32, x: i32, baseline: i32, color: (u8, u8, u8), bold: bool) -> f32 {
        text_face(self.c, self.look, face, s, size, x, baseline, color, bold)
    }
    fn width_face(&mut self, face: &str, s: &str, size: f32, bold: bool) -> f32 {
        self.look.width_face(face, s, size, bold)
    }
    fn text_run(&mut self, f: &phai_surface::RunFace, s: &str, x: i32, baseline: i32, color: (u8, u8, u8)) -> f32 {
        text_run(self.c, self.look, f.face, s, f.size, x, baseline, color, f.bold, f.italic)
    }
    fn width_run(&mut self, f: &phai_surface::RunFace, s: &str) -> f32 {
        self.look.width_run(f.face, s, f.size, f.bold, f.italic)
    }
    fn metrics_run(&mut self, f: &phai_surface::RunFace) -> Option<phai_surface::RunMetrics> {
        Some(self.look.metrics_run(f.face, f.size, f.bold, f.italic))
    }
    fn stand_in_for(&mut self, face: &str) -> Option<String> {
        self.look.stand_in_for(face, false, false).map(str::to_string)
    }
    fn icon(&mut self, name: &str, x: i32, y: i32, color: (u8, u8, u8)) {
        // a look made without every icon (phai-app's) draws each the first time, then keeps it
        if !self.look.icons.contains_key(name) {
            if let Some(m) = crate::icon_keyed(name, self.look.scale) {
                self.look.icons.insert(name.to_string(), m);
            }
        }
        icon(self.c, self.look, name, x, y, color);
    }
    /// A program's own colour icon with its soft shadow (Phai's "help" has its colour icon as
    /// "mark"); Phai's line icon in `color` when there is none of that name.
    fn app_icon(&mut self, name: &str, r: phai_surface::Rect, color: (u8, u8, u8)) {
        let colour = if name == "help" { "mark" } else { name };
        if !app_icon(self.c, self.look, colour, r.w.min(r.h), r.x, r.y, false) {
            self.icon_sized(name, r, color);
        }
    }
    /// The dock's tile under the pointer: the colour icon glowing emerald in place of its shadow.
    fn app_icon_lit(&mut self, name: &str, r: phai_surface::Rect, color: (u8, u8, u8), lit: bool) {
        let colour = if name == "help" { "mark" } else { name };
        if !app_icon(self.c, self.look, colour, r.w.min(r.h), r.x, r.y, lit) {
            self.icon_sized(name, r, color);
        }
    }
    /// The canvas's own blurred shadow, as the program panel had it.
    fn shadow(&mut self, r: phai_surface::Rect, radius: f32) {
        self.c.shadow(from_surface(r), radius, 28.0, 10, 0.6);
    }
    fn shadow_soft(&mut self, r: phai_surface::Rect, radius: f32, blur: f32, dy: i32, alpha: f32) {
        self.c.shadow(from_surface(r), radius, blur, dy, alpha);
    }
    /// The frost kept to `only` by the canvas's clip, its corners still `r`'s (a window's title bar).
    fn frost_in(&mut self, r: phai_surface::Rect, radius: f32, dark: f32, only: phai_surface::Rect) {
        let keep = self.c.clip;
        self.c.clip = self.c.clip.intersect(&from_surface(only));
        self.frost(r, radius, dark);
        self.c.clip = keep;
    }
    /// The screen's pixels for each of the form's units (2 at 200 %): what phai-surface makes as a
    /// picture (a chart's shapes, a path) is made at the screen's own pixels, never enlarged.
    fn scale(&self) -> f32 {
        self.c.scale
    }
    fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: phai_surface::Rect) {
        // at its own size on a screen at 100 % (a web page at the screen's resolution): copied
        // straight in; scaled, `dest` is in the form's units and the picture is laid over the
        // screen's pixels it covers (pixel for pixel when it was made at the screen's scale)
        if self.c.scale == 1.0 && dest.w == w as i32 && dest.h == h as i32 {
            return self.c.rgba_at(rgba, w, h, dest.x, dest.y);
        }
        // made at the screen's own pixels for `dest` (a film's frame at 150 %): copied straight
        // in too, pixel for pixel, never scaled again (sharp, and a film's 1080p frame costs a copy)
        let k = self.c.scale;
        if (dest.w as f32 * k).round() as usize == w && (dest.h as f32 * k).round() as usize == h {
            return self.c.rgba_at(rgba, w, h, dest.x, dest.y);
        }
        // premultiplied 0xAARRGGBB, as the canvas blends them
        let pic: Vec<u32> = rgba.chunks_exact(4).map(|p| {
            let a = p[3] as u32;
            let m = |c: u8| (c as u32 * a + 127) / 255;
            a << 24 | m(p[0]) << 16 | m(p[1]) << 8 | m(p[2])
        }).collect();
        self.c.picture_scaled(&pic, w, h, from_surface(dest), 1.0);
    }
    fn stops(&mut self, s: &str) -> Vec<usize> {
        phai_font::shape::caret_stops(s)
    }
    fn breaks(&mut self, s: &str) -> Vec<usize> {
        self.look.words.get_or_insert_with(Default::default).breaks(s)
    }
}

fn draw_server(c: &mut Canvas, look: &mut Look, r: Rect, s: &ServerView) {
    // the form, designed in Phai Studio (server_manager.phf): the pages' rows with the sliding
    // pill, the divider, the page's name, the backup and power buttons
    let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
    let live = crate::server_manager::live(s);
    phai_surface::draw(&mut Surface { c, look }, &crate::server_manager_ui::FORM, to_surface(r), &live, Some(&springs));
    // each page's body is the form's too (server_manager.rs `body`)
}

pub const SUDO_W: i32 = 440;
pub const SUDO_H: i32 = 240;

pub const SETUP_W: i32 = 640;
pub const SETUP_H: i32 = 450;

/// The boot screen over what `c` has (its green ground), as the owner asked (2026-12-05: "สกรีน
/// สีเขียวๆ แล้วมี progress bar ว่าโหลดได้กี่ %", "ด้านล่างก็มีสถานะ บอกว่ากำลังทำอะไรอยู่"): boot.phf,
/// designed in Phai Studio (boot.rs fills it): the mark in the middle, under it the liquid bar and
/// its percent, the status in Thai, the step's own name, what did not start.
pub fn boot_screen(c: &mut Canvas, look: &mut Look, k: f32, phase: f32, status: &str, step: &str, failed: &[String]) {
    let l = crate::boot::screen(k, phase, status, step, failed);
    crate::boot::draw(c, look, &l);
}

/// The boot screen's trouble page (the owner, 2026-12-05: "ถ้าโหลดไม่ผ่าน แล้วทำยังไง?", "ทำทั้งสามข้อเลย"):
/// drawn by phai-splash when the desktop does not come, boot.phf's card: what went wrong, in Thai,
/// and the keys that do something about it. `title` says what happened; `failed`, the steps that
/// did not start; `live`, from the CD (no recovery entry to start once: hold Shift).
pub fn boot_trouble(c: &mut Canvas, look: &mut Look, title: &str, failed: &[String], live: bool) {
    let l = crate::boot::trouble(title, failed, live);
    crate::boot::draw(c, look, &l);
}

/// An icon on the desktop itself (the owner, 2026-12-02: "แสดง icon ที่หน้า desktop เลย").
pub struct DeskIcon {
    pub label: &'static str,
    pub icon: &'static str,
    pub cmd: &'static str,
}

/// Phai Server's desktop icons.
pub const SERVER_DESK_ICONS: [DeskIcon; 4] = [
    DeskIcon { label: "จัดการเซิร์ฟเวอร์ไผ่", icon: "server", cmd: "server-manager" },
    DeskIcon { label: "ตั้งค่าไผ่", icon: "settings", cmd: "settings" },
    DeskIcon { label: "ไผ่มีอะไรให้", icon: "help", cmd: "about" },
    // the last, as on the Desktop: shown on the live CD only
    DeskIcon { label: "ติดตั้งไผ่", icon: "install", cmd: "setup" },
];

/// The desktop icons of this edition (the last is the installer, shown on the live CD).
pub fn desk_list() -> &'static [DeskIcon] {
    if server() {
        &SERVER_DESK_ICONS
    } else {
        static LIST: std::sync::OnceLock<Vec<DeskIcon>> = std::sync::OnceLock::new();
        LIST.get_or_init(|| {
            let wine = wine_here();
            DESK_ICONS.iter().filter(|d| present(d.cmd, wine)).map(|d| DeskIcon { label: d.label, icon: d.icon, cmd: d.cmd }).collect()
        })
    }
}

pub const DESK_ICONS: [DeskIcon; 5] = [
    DeskIcon { label: "ไผ่มีอะไรให้", icon: "mark", cmd: "about" },
    DeskIcon { label: "ไฟล์ไผ่", icon: "files", cmd: "phai-files" },
    DeskIcon { label: "สะพานไผ่", icon: "saphan", cmd: "wine winefile" },
    DeskIcon { label: "ตั้งค่าไผ่", icon: "settings", cmd: "settings" },
    DeskIcon { label: "ติดตั้งไผ่", icon: "install", cmd: "setup" },
];

/// Whether the desktop shows program icons at its side (no: the program panel has them all).
pub const DESK_ICONS_SHOWN: bool = false;

/// The sizes Ctrl and the wheel step through (the owner, 2026-12-02: "กด ctrl + scollbar icon ลด
/// ขาด เหมือน windows").
pub const ICON_SIZES: [i32; 8] = [20, 24, 28, 32, 40, 48, 56, 64];
/// Small by default (the owner, 2026-12-02: "icon ตรงหน้า desktop ใหญ่ไป", "มากๆ").
pub const ICON_DEFAULT: i32 = 28;

/// One step bigger (`up`) or smaller from `px`.
pub fn icon_step(px: i32, up: bool) -> i32 {
    let i = ICON_SIZES.iter().position(|&s| s >= px).unwrap_or(1);
    if up { ICON_SIZES[(i + 1).min(ICON_SIZES.len() - 1)] } else { ICON_SIZES[i.saturating_sub(1)] }
}

/// What Phai gives, shown plainly (the owner, 2026-12-02: "เราต้องชู สิ่งที่เรามีและจัดให้").
pub const SHOWCASE_W: i32 = 760;
pub const SHOWCASE_H: i32 = 440;

/// The settings a person can change, each with its default (the owner, 2026-12-02: "ถ้าใน การ
/// config ไม่มีแบบ gui ก็จัดให้เขาเลย พร้อม default").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// 0 Kedmanee (default), 1 Pattachote.
    pub thai_layout: u8,
    /// The language people read (`language = th` or `en`), chosen when installing: 0 Thai
    /// (default), 1 English. The installer speaks it today; the rest of the system follows as its
    /// words get English (desktop/HANDOFF.md).
    pub language: u8,
    /// Windows programs draw on Phai's screen (Wine's Wayland driver); default on.
    pub wine_wayland: bool,
    /// The machine looks for a new version by itself and says so (update_card.rs); off: only when asked.
    pub update_look: bool,
    /// The desktop icons' size (Ctrl + the wheel); default 40.
    pub icon_px: i32,
    /// The text size (`text_size = 16`), 11 to 24 pixels at 100 %; default 13 (TEXT_DEFAULT).
    pub text_px: i32,
    /// Windows pour into and out of their dock tile (the genie, 1 s) instead of fading where they
    /// stand (400 ms); default off (the owner, 2026-12-05: fading by default, the genie kept as a
    /// choice in ตั้งค่า: "เก็บไว้ ก็ได้ ... เสียดายทำไปแล้ว", "ตั้ง เป็น option ใน display").
    pub genie: bool,
    /// The dock hides while the window in front is maximized or full screen, and comes back at the
    /// screen's bottom edge (`dock_hide = no` to keep it; the owner, 2026-12-21: "ถ้าเปิด window maximized
    /// ให้ซ่อน dock ด้านล่าง"); default on.
    pub dock_hide: bool,
    /// Windows move on the screen (`motion = off`: opening, closing, maximizing and the dock at once,
    /// for people whom movement troubles); default on.
    pub motion: bool,
    /// The screen's size chosen in ตั้งค่า (`screen = 1920x1080`); None: the screen's own best.
    pub screen: Option<(u16, u16)>,
    /// A second screen goes on where the first one ends (`second = wide`) rather than show the same picture; default off.
    pub wide: bool,
    /// How large everything is drawn (`scale = 150` for 150 %); None: from the screen's own size
    /// ([`auto_scale`]).
    pub scale: Option<u16>,
    /// The screen's refresh chosen in แผงควบคุม (`refresh = 60`); None: the screen's highest (and 60
    /// while the battery saver is on). The owner, 2026-12-07: "สามารถลด refresh rate ได้ถ้าต้องการ".
    pub refresh: Option<u32>,
    /// The dock's programs by command (`dock = CMD`, one line each, in order); None: the edition's
    /// own. Pinned and unpinned from the right-click menu.
    pub dock: Option<Vec<String>>,
    /// The installed programs after the dock's line, in order (`installed = CMD`, one line each).
    pub installed: Vec<String>,
    /// The theme Phai's programs wear on this desktop when people let them follow the system
    /// (`theme = light|dark|phai`, a Studio theme's name; phai-ui's `system_theme` reads it, Phai Office's
    /// ตามระบบ follows it; the owner, 2026-12-13). None: not written, the programs take the Desktop's
    /// own emerald glass. Kept as written, so the window's other choices never lose it.
    pub theme: Option<String>,
    /// The screen's size now, to light its button (not written).
    pub now: (u16, u16),
    /// Lines about the machine, filled when the window opens.
    pub machine: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { thai_layout: 0, language: 0, wine_wayland: true, update_look: true, icon_px: ICON_DEFAULT, text_px: TEXT_DEFAULT, genie: false, dock_hide: true, motion: true, screen: None, wide: false, scale: None, refresh: None, dock: None, installed: vec![], theme: None, now: (0, 0), machine: vec![] }
    }
}

impl Settings {
    /// From `key = value` lines (/etc/phai/desktop.conf); anything unknown keeps its default.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for l in text.lines() {
            let Some((k, v)) = l.split_once('=') else { continue };
            match (k.trim(), v.trim()) {
                ("thai_layout", "pattachote") => s.thai_layout = 1,
                ("thai_layout", _) => s.thai_layout = 0,
                ("language", v) => s.language = (v == "en") as u8,
                ("wine_wayland", "no") => s.wine_wayland = false,
                ("wine_wayland", _) => s.wine_wayland = true,
                ("update_look", v) => s.update_look = v != "no",
                // Phai's own word "pour", or the one the world knows, "genie" (the owner, 2026-12-05: both)
                ("windows", v) => s.genie = v == "pour" || v == "genie",
                ("dock_hide", v) => s.dock_hide = v != "no",
                ("motion", v) => s.motion = !matches!(v, "off" | "no"),
                ("screen", v) => s.screen = v.split_once('x').and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))),
                ("second", v) => s.wide = v == "wide",
                ("scale", v) => s.scale = v.trim_end_matches('%').trim().parse().ok().filter(|p| scale_choices().contains(p)),
                ("refresh", v) => s.refresh = v.trim_end_matches("Hz").trim().parse().ok().filter(|h| (24..=360).contains(h)),
                ("desktop_icons", v) => s.icon_px = v.parse::<i32>().ok().filter(|p| ICON_SIZES.contains(p)).unwrap_or(ICON_DEFAULT),
                // a line each: a command may hold any character but a line's end
                ("dock", v) if !v.is_empty() => {
                    let d = s.dock.get_or_insert_with(Vec::new);
                    if d.len() < MAX_PINS && !d.iter().any(|c| c == v) {
                        d.push(v.to_string());
                    }
                }
                ("installed", v) if !v.is_empty() => {
                    if s.installed.len() < MAX_KEPT && !s.installed.iter().any(|c| c == v) {
                        s.installed.push(v.to_string());
                    }
                }
                // one word of letters (a theme's name), as it is: a later Studio's theme is kept, not lost
                ("theme", v) if !v.is_empty() && v.len() <= 32 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') => s.theme = Some(v.to_string()),
                ("text_size", v) => s.text_px = v.parse::<i32>().ok().filter(|p| TEXT_SIZES.contains(p)).unwrap_or(TEXT_DEFAULT),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        let mut t = format!(
            "# Phai Desktop's settings, written by the settings window (ตั้งค่า)\nthai_layout = {}\nlanguage = {}\nwine_wayland = {}\nupdate_look = {}\ndesktop_icons = {}\nwindows = {}\n",
            if self.thai_layout == 1 { "pattachote" } else { "kedmanee" },
            if self.language == 1 { "en" } else { "th" },
            if self.wine_wayland { "yes" } else { "no" },
            if self.update_look { "yes" } else { "no" },
            self.icon_px,
            if self.genie { "pour" } else { "fade" }
        );
        if !self.dock_hide {
            t.push_str("dock_hide = no\n");
        }
        if !self.motion {
            t.push_str("motion = off\n");
        }
        if let Some((w, h)) = self.screen {
            t.push_str(&format!("screen = {w}x{h}\n"));
        }
        if self.wide {
            t.push_str("second = wide\n");
        }
        if let Some(p) = self.scale {
            t.push_str(&format!("scale = {p}\n"));
        }
        if let Some(hz) = self.refresh {
            t.push_str(&format!("refresh = {hz}\n"));
        }
        if self.text_px != TEXT_DEFAULT {
            t.push_str(&format!("text_size = {}\n", self.text_px));
        }
        if let Some(theme) = &self.theme {
            t.push_str(&format!("theme = {theme}\n"));
        }
        if let Some(d) = &self.dock {
            // ไผ่ first, so an empty dock (ไผ่ alone) is still written
            t.push_str("dock = programs\n");
            for c in d.iter().filter(|c| c.as_str() != "programs" && !c.contains('\n')) {
                t.push_str(&format!("dock = {c}\n"));
            }
        }
        for c in self.installed.iter().filter(|c| !c.contains('\n')) {
            t.push_str(&format!("installed = {c}\n"));
        }
        t
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Set {
    Layout(u8),
    WineWayland,
    /// ซ่อน Dock เมื่อหน้าต่างเต็มจอ, switched.
    DockHide,
    /// หารุ่นใหม่ให้เอง.
    UpdateLook,
    Defaults,
    /// ผู้ใช้ของเครื่อง: phai-users, after the owner's password.
    Users,
    /// How windows open and close: false fading where they stand, true the genie.
    Windows(bool),
    /// The screen's size, one of SCREEN_SIZES.
    Screen(u16, u16),
}

/// The screen sizes ตั้งค่า offers (a VM's window or a screen that can show more): the common wide
/// ones; a size the screen lacks is refused with a word.
pub const SCREEN_SIZES: [(u16, u16); 3] = [(1280, 800), (1600, 900), (1920, 1080)];

/// แผงควบคุม's size: its form's (control_panel.phf).
pub const CONTROL_W: i32 = 1000;
pub const CONTROL_H: i32 = 640;

/// แผงควบคุม: the form designed in Phai Studio, drawn by phai-surface on the window's dark glass.
fn draw_control(c: &mut Canvas, look: &mut Look, r: Rect, l: &phai_surface::Live) {
    let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
    phai_surface::draw(&mut Surface { c, look }, &crate::control_panel_ui::FORM, to_surface(r), l, Some(&springs));
    // an open combo's list, over the other controls
    phai_surface::draw_over(&mut Surface { c, look }, &crate::control_panel_ui::FORM, to_surface(r), l, Some(&springs));
}

/// The arrow pointer at (x, y), its tip there.
pub fn pointer(c: &mut Canvas, x: i32, y: i32) {
    use phai_font::Cmd;
    let pts = [(0.0, 0.0), (0.0, 18.0), (4.6, 14.2), (7.6, 21.0), (10.8, 19.6), (7.9, 13.0), (13.4, 13.0)];
    let shape = |k: f32| {
        let mut v = vec![Cmd::Move(pts[0].0 * k, -pts[0].1 * k)];
        for p in &pts[1..] {
            v.push(Cmd::Line(p.0 * k, -p.1 * k));
        }
        v.push(Cmd::Close);
        v
    };
    let paint = |c: &mut Canvas, b: &phai_font::raster::Bitmap, ox: i32, oy: i32, col: (u8, u8, u8), alpha: f32| {
        let a: Vec<u8> = b.cov.iter().map(|&v| (v as f32 * alpha) as u8).collect();
        c.mask(&a, b.w, b.h, ox + b.left, oy + b.top, col);
    };
    let outer = phai_font::raster::rasterize(&shape(1.18), 1.0, 0.0);
    paint(c, &outer, x + 1, y + 2, (0, 0, 0), 0.35);
    paint(c, &outer, x - 1, y - 1, (4, 30, 18), 1.0);
    let inner = phai_font::raster::rasterize(&shape(1.0), 1.0, 0.0);
    paint(c, &inner, x + 1, y + 2, (240, 255, 247), 1.0);
}

/// The pointer at (x, y): `cur` (its hotspot there) over a soft shadow, or the drawn arrow.
pub fn draw_cursor(c: &mut Canvas, cur: Option<&crate::cursor::Cursor>, x: i32, y: i32) {
    let Some(cur) = cur else {
        pointer(c, x, y);
        return;
    };
    // the cursor's picture is at the physical size (drawn at 24 x scale), its hotspot in its pixels
    let (x, y) = c.phys_at(x, y);
    let (ox, oy) = (x - cur.hot.0, y - cur.hot.1);
    let v = c.visible_px(Rect::new(ox, oy, cur.w as i32 + 2, cur.h as i32 + 3));
    // the shadow: the cursor's own shape, dark, a little lower
    for py in v.y..v.bottom() {
        for px in v.x..v.right() {
            let (sx, sy) = (px - ox - 1, py - oy - 2);
            if sx < 0 || sy < 0 || sx >= cur.w as i32 || sy >= cur.h as i32 {
                continue;
            }
            let a = (cur.px[sy as usize * cur.w + sx as usize] >> 24) * 90 / 255;
            if a > 0 {
                let i = py as usize * c.w + px as usize;
                c.px[i] = over(c.px[i], a << 24);
            }
        }
    }
    for py in v.y..v.bottom().min(oy + cur.h as i32) {
        for px in v.x..v.right().min(ox + cur.w as i32) {
            let p = cur.px[(py - oy) as usize * cur.w + (px - ox) as usize];
            if p >> 24 > 0 {
                let i = py as usize * c.w + px as usize;
                c.px[i] = over(c.px[i], p);
            }
        }
    }
}

/// Where the pointer may be drawn (to redraw only there when only it moved): wide enough for any
/// cursor of the set at 32 px, whatever its hotspot (a program's larger one: `cursor_rect`).
pub fn pointer_rect(x: i32, y: i32) -> Rect {
    Rect::new(x - 34, y - 34, 70, 70)
}

/// Where `cur` is drawn with its hotspot at (x, y), its shadow too.
pub fn cursor_rect(cur: &crate::cursor::Cursor, x: i32, y: i32) -> Rect {
    Rect::new(x - cur.hot.0 - 1, y - cur.hot.1 - 1, cur.w as i32 + 4, cur.h as i32 + 5)
}

/// การตั้งค่าด่วน (crate::quick): the form quick.phf in desktop.css's look under the menu bar at the
/// right, as large as the desktop's words (drawn through phai-surface's Scaled, [`words_at_own_size`]
/// so they do not grow twice), its switch under the pointer lit.
fn quick_panel(c: &mut Canvas, look: &mut Look, q: &crate::quick::Quick) {
    let area = crate::quick::area(c.logical().w, menubar_h());
    let live = crate::quick::live(q);
    let springs = SWELL.with(|m| phai_surface::Springs { all: m.borrow().iter().map(|(k, v)| (k.clone(), phai_surface::Spring { pos: *v, vel: 0.0, target: *v })).collect() });
    let scale = crate::quick::zoom();
    words_at_own_size(|| phai_surface::draw(&mut phai_surface::Scaled { inner: &mut Surface { c, look }, scale }, &crate::quick_ui::FORM, area, &live, Some(&springs)));
}

/// Alt+Tab (desktop/docs/windows-like.md): the switcher form (switcher.phf) in the middle of the
/// screen, its card in desktop.css's look, the windows' cards on it (crate::switcher).
pub fn switcher(c: &mut Canvas, look: &mut Look, cards: &[crate::switcher::Card], chosen: usize) {
    let l = c.logical();
    let live = crate::switcher::live(cards, chosen, l.w, l.h);
    phai_surface::draw(&mut Surface { c, look }, &crate::switcher_ui::FORM, to_surface(crate::switcher::area(l.w, l.h, cards.len())), &live, None);
}

/// A place on the screen for a window, in twelfths of the work area (x, y, w, h): the area between
/// the menu bar and the dock's top, as maximized windows have (desktop/docs/windows-like.md, Snap).
pub type Zone = (i32, i32, i32, i32);

/// The whole place of a zone on a `w` x `h` screen, title bar included.
pub fn zone_outer(w: i32, h: i32, z: Zone) -> Rect {
    let m = work_area(w, h);
    let (top, bottom) = (menubar_h(), m.bottom());
    let x0 = z.0 * w / 12;
    let x1 = (z.0 + z.2) * w / 12;
    let y0 = top + z.1 * (bottom - top) / 12;
    let y1 = top + (z.1 + z.3) * (bottom - top) / 12;
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// A zone's content (under its title bar), what the program is told to fill.
pub fn zone_rect(w: i32, h: i32, z: Zone) -> Rect {
    let o = zone_outer(w, h, z);
    Rect::new(o.x, o.y + title_h(), o.w, o.h - title_h())
}

/// What a window dragged with the pointer at (x, y) would do: the left or right half at those
/// edges (a quarter near the corners), the whole area at the top edge (maximize: the full zone).
pub fn edge_zone(x: i32, y: i32, w: i32, h: i32) -> Option<Zone> {
    let m = work_area(w, h);
    let corner = 80;
    let left = x <= 1;
    let right = x >= w - 2;
    if left || right {
        let cx = if left { 0 } else { 6 };
        if y < menubar_h() + corner {
            return Some((cx, 0, 6, 6));
        }
        if y > m.bottom() - corner {
            return Some((cx, 6, 6, 6));
        }
        return Some((cx, 0, 6, 12));
    }
    (y <= 1).then_some((0, 0, 12, 12))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A film's frame drawn alone ([`draw_inside`]) leaves the very pixels the whole scene drawn again would: a window over another,
    /// see-through at its foot, a smaller window over its corner, the bars. Where more than the picture would change, [`inside`] says no.
    #[test]
    fn a_films_frame_drawn_alone_is_the_whole_scene_drawn_again() {
        // another test's look between the two drawings would be told as a difference
        let _held = crate::personalize::trying();
        let (w, h) = (1366usize, 768usize);
        let film = |n: u32| -> Vec<u32> {
            (0..w * 700).map(|i| if i / w < 640 { 0xFF00_0000 | (i as u32).wrapping_mul(n * 2 + 3) & 0xFF_FFFF } else { 0x4010_2030 }).collect()
        };
        let under = vec![0xFF80_4020u32; 400 * 300];
        let small = vec![0xFF20_40F0u32; 200 * 120];
        let (one, two) = (film(1), film(2));
        fn win<'a>(px: &'a [u32], pw: usize, r: Rect, active: bool, clear: bool) -> WinView<'a> {
            let src = Rect::new(0, 0, r.w, r.h);
            WinView { title: "วิดีโอไผ่ · Phai Video", rect: r, pic: Some((px, pw, src, src)), active, lines: &[], setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![], clear }
        }
        let scene = |pic: &[u32], act: &dyn Fn(&Scene)| {
            let s = Scene {
                full_screen: false,
                cursor: None,
                windows: vec![win(&under, 400, Rect::new(300, 90, 400, 300), false, false), win(pic, w, Rect::new(0, 68, w as i32, 700), true, true), win(&small, 200, Rect::new(1100, 560, 200, 120), false, false)],
                dock_held: None,
                tasks: vec![],
                app: "",
                live: false,
                icon_px: ICON_DEFAULT,
                springs: None,
                programs: None,
                ctx: None,
                person: "",
                thai: true,
                caps: false,
                when: when(1_700_000_000),
                pointer: (500, 300),
                hover: None,
                volume: None,
                battery: None,
                drives: 0,
                login: None,
                notice: None,
                update: None,
                power_ask: None,
                secure: None,
                toast: None,
                ghosts: vec![],
                quick: None, bell: None, unread: false,
                switcher: None,
                snap_target: None,
                phai_menu: None,
            };
            act(&s);
        };
        let screen = Rect::new(0, 0, w as i32, h as i32);
        let mut look = crate::look(w, h);
        let (mut a, mut b) = (Canvas::new(w, h), Canvas::new(w, h));
        let full = std::cell::RefCell::new((&mut a, &mut b, &mut look));
        // the film's rows above the small window's glass
        let clip = Rect::new(0, 110, w as i32, 300);
        let took = std::cell::Cell::new([std::time::Duration::ZERO; 2]);
        scene(&one, &|s| {
            let (a, _, look) = &mut *full.borrow_mut();
            draw(a, look, s);
        });
        scene(&two, &|s| {
            let (a, b, look) = &mut *full.borrow_mut();
            assert!(inside(s, 1, clip, screen, 1.0));
            // its rounded foot, the title of the window over it, a place outside it
            for no in [Rect::new(0, 110, w as i32, 658), Rect::new(0, 110, w as i32, 440), Rect::new(0, 40, w as i32, 400)] {
                assert!(!inside(s, 1, no, screen, 1.0), "{no:?}");
            }
            let t = std::time::Instant::now();
            draw(b, look, s);
            let whole = t.elapsed();
            a.clip = clip;
            let t = std::time::Instant::now();
            draw_inside(a, look, s, 1);
            took.set([whole, t.elapsed()]);
            for y in clip.y..clip.bottom() {
                let r = y as usize * w..(y as usize + 1) * w;
                assert!(a.px[r.clone()] == b.px[r], "row {y}");
            }
        });
        eprintln!("the scene {:?}, the film's frame alone {:?}", took.get()[0], took.get()[1]);
    }

    /// The installer from the CD is locked (the owner, 2026-12-21: "ตอนติดตั้ง ควรเอาปุ่ม close หน้าต่างออก"):
    /// a press on its lights, its title or its grip reaches nothing; its page still takes presses.
    #[test]
    fn the_locked_installer_takes_presses_on_its_page_alone() {
        let c = Rect::new(200, 150, 560, 360);
        let f = frame(c);
        let mut seen = std::collections::BTreeSet::new();
        for y in (f.y - 8..f.bottom() + 8).step_by(2) {
            for x in (f.x - 8..f.right() + 8).step_by(2) {
                if let Some(p) = part_of(c, true, true, x, y) {
                    seen.insert(format!("{p:?}"));
                    assert_eq!(locked_part(p), (p == Part::Content).then_some(Part::Content), "{p:?} at {x},{y}");
                }
            }
        }
        // every part was met, so each was checked
        for p in ["Close", "Maximize", "Minimize", "Title", "Edge(1)", "Edge(2)", "Edge(4)", "Edge(8)", "Edge(5)", "Edge(6)", "Edge(9)", "Edge(10)", "Content"] {
            assert!(seen.contains(p), "{p} not met");
        }
    }

    /// A picture made at the screen's own pixels for its place (a film's frame at 150 %) is copied
    /// pixel for pixel, not scaled again; one of another size is still scaled into its place.
    #[test]
    fn a_picture_at_the_screens_pixels_is_copied_at_any_scale() {
        use phai_surface::Painter;
        for k in [1.0f32, 1.25, 1.5, 2.0] {
            let (dw, dh) = (10, 6);
            let (w, h) = ((dw as f32 * k).round() as usize, (dh as f32 * k).round() as usize);
            // every pixel its own colour, so a scaled copy could not match
            let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i * 7) as u8, (i * 13) as u8, (i * 29) as u8, 255]).collect();
            let mut c = Canvas::scaled(64, 64, k);
            let mut look = crate::look(64, 64);
            Surface { c: &mut c, look: &mut look }.image(&rgba, w, h, phai_surface::Rect::new(4, 3, dw, dh));
            let (px, py) = c.phys_at(4, 3);
            for y in 0..h {
                for x in 0..w {
                    let p = &rgba[(y * w + x) * 4..];
                    let want = 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
                    assert_eq!(c.px[(py as usize + y) * c.w + px as usize + x], want, "scale {k}, ({x}, {y})");
                }
            }
        }
        // half the size: scaled into its place, not copied into a corner
        let rgba = vec![255u8; 5 * 3 * 4];
        let mut c = Canvas::scaled(64, 64, 2.0);
        let mut look = crate::look(64, 64);
        Surface { c: &mut c, look: &mut look }.image(&rgba, 5, 3, phai_surface::Rect::new(0, 0, 10, 6));
        assert_eq!(c.px[11 * c.w + 19], 0xFFFF_FFFF, "the far corner of its place is covered");
    }

    /// A name drawn in its own face (a font menu's row): Charm's Latin is wider than the
    /// desktop's; a face not installed is drawn in the desktop's fonts; bold stays the desktop's;
    /// the faces kept are bounded.
    #[test]
    fn a_name_in_its_own_face() {
        use phai_font::system::FontName;
        use phai_surface::Painter;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai");
        let charm = FontName { family: "Charm".into(), thai: true, path: dir.join("charm/Charm-Regular.ttf"), index: 0 };
        let mut c = Canvas::new(200, 40);
        let mut look = crate::look(200, 40);
        look.faces = Faces::with_list(vec![charm]);
        let mut s = Surface { c: &mut c, look: &mut look };
        let plain = s.width("Charm abc", 14.0, false);
        let own = s.width_face("charm", "Charm abc", 14.0, false);
        assert!((own - plain).abs() > 1.0, "Charm's own widths: {own} against {plain}");
        assert_eq!(s.width_face("No Such Font", "Charm abc", 14.0, false), plain, "not installed: the desktop's");
        assert_eq!(s.width_face("Charm", "Charm abc", 14.0, true), s.width("Charm abc", 14.0, true), "bold: the desktop's");
        // Thai the face lacks still shows (its letters from the desktop's fonts): drawn, not empty
        let drawn = s.text_face("Charm", "Charm สวัสดี", 14.0, 2, 28, (0, 0, 0), false);
        assert!(drawn > own * 0.5);
        assert!(c.px != Canvas::new(200, 40).px, "something drawn");
        for i in 0..(Faces::MAX_FONTS + 5) {
            look.faces.load(&format!("none {i}"));
        }
        assert!(look.faces.fonts.len() <= Faces::MAX_FONTS, "bounded: {}", look.faces.fonts.len());
    }

    /// A bold run in a face that lacks some of its letters (Thai in Times New Roman; here Latin in
    /// Noto Sans Thai, which has a bold face): the letters the face lacks are bold too, wider and
    /// darker than the regular run's (ใบไผ่'s bold Thai header row, phai-office's session, 2026-12-08).
    #[test]
    fn letters_a_bold_face_lacks_are_bold_too() {
        use phai_font::system::FaceName;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
        let face = |file: &str, weight: u16| FaceName { family: "Noto Sans Thai".into(), legacy: None, path: dir.join(file), index: 0, weight, italic: false };
        let mut look = crate::look(400, 60);
        look.faces = Faces::with_faces(vec![face("NotoSansThai-Regular.ttf", 400), face("NotoSansThai-Bold.ttf", 700)]);
        let s = "Header Price Total";
        let (regular, bold) = (look.width_run(Some("Noto Sans Thai"), s, 20.0, false, false), look.width_run(Some("Noto Sans Thai"), s, 20.0, true, false));
        assert!(bold > regular + 2.0, "bold Latin from the bold fonts: {bold} against {regular}");
        let ink = |look: &mut Look, b: bool| {
            let mut c = Canvas::new(400, 60);
            text_run(&mut c, look, Some("Noto Sans Thai"), s, 20.0, 4, 40, (255, 255, 255), b, false);
            c.px.iter().filter(|&&p| p & 0xFF >= 0x80).count()
        };
        let (thin, heavy) = (ink(&mut look, false), ink(&mut look, true));
        assert!(heavy as f32 > thin as f32 * 1.15, "drawn bold: {heavy} lit pixels against {thin}");
        // Thai the face has: its own bold face, not made up and not from the fallback
        let th = "ราคาบาท";
        assert!(look.width_run(Some("Noto Sans Thai"), th, 20.0, true, false) > look.width_run(Some("Noto Sans Thai"), th, 20.0, false, false));
    }

    /// A family not installed, given later as a private font (a document's own, carried in its file;
    /// phai_font::private): runs asked before are drawn in a stand-in, and in the family once it is
    /// given (phai-office's session, 2026-12-08).
    #[test]
    fn a_font_given_later_is_drawn_in_place_of_its_stand_in() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai/kanit");
        let Ok(bold) = std::fs::read(dir.join("Kanit-Bold.ttf")) else { return eprintln!("skipped: no Kanit here") };
        let mut look = crate::look(400, 60);
        look.faces = Faces::with_faces(Vec::new());
        let name = "Phai Display Test Kanit";
        let s = "Kanit ภาษาไทย";
        let before = look.width_run(Some(name), s, 20.0, true, false);
        assert!(!look.faces.load_run(name, true, false), "not installed, not given");
        phai_font::private::add(name, bold.clone()).unwrap();
        assert!(look.faces.load_run(name, true, false), "found once given");
        let after = look.width_run(Some(name), s, 20.0, true, false);
        let own = phai_font::Font::parse(bold).unwrap();
        // the same as Kanit Bold installed would give
        let mut installed = crate::look(400, 60);
        installed.faces = Faces::with_faces(vec![phai_font::system::FaceName { family: name.into(), legacy: None, path: dir.join("Kanit-Bold.ttf"), index: 0, weight: 700, italic: false }]);
        let want = installed.width_run(Some(name), s, 20.0, true, false);
        assert!((after - want).abs() < 0.01, "drawn in its own face now: {after}, Kanit Bold {want} (the stand-in {before})");
        // its own bold face, nothing made up
        let run = look.faces.runs.get(&(name.to_lowercase(), true, false)).unwrap().as_ref().unwrap();
        assert!(!run.fake_bold && run.font.weight() == own.weight());
    }

    /// A font file looked at before it is installed (ฟอนต์, phai-font-manager): given as a private face
    /// under a name of its own, its name in a list is drawn in it (text_face), not in the regular
    /// fonts; a face not given is the regular fonts' width.
    #[test]
    fn a_font_not_installed_yet_is_drawn_by_its_given_name() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai/kanit");
        let Ok(bold) = std::fs::read(dir.join("Kanit-Bold.ttf")) else { return eprintln!("skipped: no Kanit here") };
        let mut look = crate::look(400, 60);
        look.faces = Faces::with_list(Vec::new());
        let name = "phai-font-manager preview 1";
        let s = "Kanit ภาษาไทย";
        let plain = look.width_face(name, s, 20.0, false);
        assert!(!look.faces.load(name));
        phai_font::private::add(name, bold).unwrap();
        assert!(look.faces.load(name), "found once given, though asked before");
        let faced = look.width_face(name, s, 20.0, false);
        assert!((faced - plain).abs() > 1.0, "drawn in its own face: {faced} against {plain}");
    }

    /// A document in Cordia New on a machine without it: Sarabun (here as a program brings it)
    /// stands in at the size that makes it as wide, in Cordia New's own line height (phai_font::
    /// substitute), and says so; installed, Cordia New is drawn itself (phai-office's session).
    #[test]
    fn a_missing_font_is_drawn_in_its_nearest_free_stand_in() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai/sarabun");
        let Ok(regular) = std::fs::read(dir.join("Sarabun-Regular.ttf")) else { return eprintln!("skipped: no Sarabun here") };
        phai_font::private::add("Sarabun", regular);
        let mut look = crate::look(400, 60);
        look.faces = Faces::with_faces(Vec::new());
        let s = "การประชุมคณะกรรมการ Committee 2026";
        let (sub, line) = phai_font::substitute::stand_in("Cordia New", |f| f == "Sarabun").unwrap();
        assert_eq!(look.stand_in_for("Cordia New", false, false), Some("Sarabun"));
        let w = look.width_run(Some("Cordia New"), s, 20.0, false, false);
        let sarabun = look.width_run(Some("Sarabun"), s, 20.0 * sub.scale, false, false);
        assert!((w - sarabun).abs() < 0.05, "{w} against Sarabun at {} pt: {sarabun}", 20.0 * sub.scale);
        let m = look.metrics_run(Some("Cordia New"), 20.0, false, false);
        assert!((m.ascent - line.ascent * 20.0).abs() < 1e-3 && (m.descent - line.descent * 20.0).abs() < 1e-3, "Cordia New's own line");
        let (_, _, _, _, _, scale) = look.run_glyphs(Some("Cordia New"), s, 20.0, false, false);
        assert_eq!(scale, sub.scale);
        // drawn: something on the canvas
        let mut c = Canvas::new(400, 60);
        text_run(&mut c, &mut look, Some("Cordia New"), s, 20.0, 4, 40, (255, 255, 255), false, false);
        assert!(c.px.iter().any(|&p| p & 0xFF >= 0x80));
        // a family with no stand-in in the table, and one that is there, say nothing
        assert_eq!(look.stand_in_for("No Such Font", false, false), None);
        assert_eq!(look.stand_in_for("Sarabun", false, false), None);
        // where Cordia New is installed (Windows), it is drawn itself
        let faces = phai_font::system::installed_faces();
        if phai_font::system::find_face(&faces, "Cordia New", false, false).is_some_and(|f| f.family.eq_ignore_ascii_case("Cordia New")) {
            let mut here = crate::look(400, 60);
            assert_eq!(here.stand_in_for("Cordia New", false, false), None);
        }
    }

    #[test]
    fn thai_time() {
        // 2026-12-02 12:00 UTC = 19:00 in Thailand, a Wednesday, 2569 BE
        let w = when(1_796_212_800);
        assert_eq!((w.hour, w.minute, w.day, w.month, w.year_be(), DAYS[w.weekday]), (19, 0, 2, 11, 2569, "พุธ"));
        let w = when(0);
        assert_eq!((w.hour, w.day, w.month, w.year_be(), DAYS[w.weekday]), (7, 1, 0, 2513, "พฤหัสบดี"));
    }

    #[test]
    fn search_finds_thai_and_english() {
        let at = |c: &str| app_index(c).unwrap();
        assert!(find("firefox").is_empty() && find("thunder").is_empty() && find("office").is_empty(), "no entries of Phai's own: installed, they come by their desktop entries (2026-12-19)");
        assert!(find("คลิก").is_empty() && apps().iter().all(|a| !a.cmd.starts_with("weston-")), "no test program of the workshop's on people's machines (2026-12-23)");
        assert_eq!(find("ล็อก"), vec![at("lock")]);
        assert_eq!(find("ผู้ดูแล"), vec![at("admin-terminal"), at("admin-keys")]);
        assert_eq!(find("ssh"), vec![at("phai-keys"), at("admin-keys")]);
        assert_eq!(find("เครื่องคิด"), vec![at("phai-calc")]);
        assert_eq!(find("ไฟล์"), vec![at("phai-files")]);
        assert_eq!(find("").len(), apps().len());
        assert!(find("zzz").is_empty());
    }

    #[test]
    fn the_corner_of_the_screen_closes_a_maximized_window() {
        for w in [800, 1366, 1920, 3840] {
            let c = Rect::new(0, title_h(), w, 700);
            assert_eq!(part_of(c, true, false, w - 1, 0), Some(Part::Close));
            for k in 0..3 {
                let b = button(c, k);
                assert_eq!(part_of(c, true, false, b.x + b.w / 2, 0), Some(LIGHTS[k as usize]));
                assert!(by_lights(w, b.x), "{w}: light {k} calls no bar");
            }
            assert_eq!(part_of(c, true, false, w / 2, 0), Some(Part::Title));
            assert!(!by_lights(w, w / 2));
            // the bar is down, or the window stands elsewhere: only the light itself
            assert_ne!(part_of(Rect::new(0, 100, w, 600), true, false, w - 1, 100 - title_h()), Some(Part::Close));
        }
    }

    #[test]
    fn frame_parts() {
        let c = Rect::new(100, 100, 400, 300);
        assert_eq!(part(c, 300, 85), Some(Part::Title));
        assert_eq!(part(c, 200, 200), Some(Part::Content));
        let b = button(c, 0);
        assert_eq!(part(c, b.x + 6, b.y + 6), Some(Part::Close));
        assert!(b.x > 470, "on the right");
        assert_eq!(part(c, button(c, 1).x + 6, b.y + 6), Some(Part::Maximize));
        assert_eq!(part(c, button(c, 2).x + 6, b.y + 6), Some(Part::Minimize));
        assert_eq!(part(c, 50, 50), None);
        // the eight directions, each with its cursor; and none of a window that may not be sized
        for framed in [true, false] {
            let f = outline(c, framed);
            let (mx, my) = (f.x + f.w / 2, f.y + f.h / 2);
            for (x, y, e, cur) in [
                (mx, f.y - 4, 1, "ns-resize"), (mx, f.bottom() + 3, 2, "ns-resize"), (f.x - 4, my, 4, "ew-resize"), (f.right() + 3, my, 8, "ew-resize"),
                (f.x - 3, f.y - 3, 5, "nwse-resize"), (f.right() + 2, f.y - 3, 9, "nesw-resize"), (f.x - 3, f.bottom() + 2, 6, "nesw-resize"),
                (f.right() + 2, f.bottom() + 2, 10, "nwse-resize"), (f.right() - 8, f.bottom() - 8, 10, "nwse-resize"), (f.x - 3, f.y + 10, 5, "nwse-resize"),
            ] {
                assert_eq!(part_of(c, framed, true, x, y), Some(Part::Edge(e)), "{framed} {x},{y}");
                assert_eq!(edge_cursor(e), cur);
                assert!(!matches!(part_of(c, framed, false, x, y), Some(Part::Edge(_))));
            }
            assert_eq!(part_of(c, framed, true, f.right() - 4, my), Some(Part::Content), "a scrollbar at the edge is the program's");
            assert_eq!(part_of(c, framed, true, f.x - 7, my), None);
        }
        // the lights win over the edge beside them, wherever they are
        for k in 0..3 {
            let b = button(c, k);
            assert_eq!(part_of(c, true, true, b.x + b.w / 2, b.y + b.h / 2), Some(LIGHTS[k as usize]));
        }
        // a window as small as can be still has a middle on each side
        let s = Rect::new(10, 10, 30, 30);
        assert_eq!((edge_of(s, 25, 6), edge_of(s, 6, 25)), (Some(1), Some(4)));
    }

    /// Every menu line of both editions has its program in that edition's list: none that cannot open.
    #[test]
    fn every_menu_line_has_its_program() {
        let common = include_str!("../../../roles/common.list");
        for (list, apps) in [(include_str!("../../../roles/server.list"), &SERVER_APPS[..]), (include_str!("../../../roles/desktop.list"), &APPS[..])] {
            let has = |p: &str| common.lines().chain(list.lines()).any(|l| l == format!("/usr/local/bin/{p}") || l == format!("apk {p}"));
            for a in apps {
                // Wine's line shows only where it is installed (`present`)
                assert!(program_of(a.cmd).is_none_or(|p| matches!(p, "wine" | "phai-security-window") || has(p)), "{}: nothing to open", a.th);
            }
        }
        // the two services and หนามไผ่, whose programs are on no CD: hidden until installed, and really in no list
        for (cmd, _) in SERVER_APPS.iter().filter_map(|a| service_of(a.cmd).map(|p| (a.cmd, p))) {
            let p = service_of(cmd).unwrap();
            assert!(!common.lines().chain(include_str!("../../../roles/server.list").lines()).any(|l| l == p), "{p}");
        }
        assert_eq!(SERVER_APPS.iter().filter(|a| service_of(a.cmd).is_some()).count(), 3);
        assert_eq!((program_of("settings"), program_of("phai-roles dns"), program_of("users")), (None, Some("phai-roles"), Some("phai-users")));
    }

    /// The Server has every program the Desktop has, under the same names and icons, and its services in a
    /// panel of their own: no service among the machine's programs, on the Desktop the network cards' alone.
    #[test]
    fn the_server_is_the_desktop_and_its_services() {
        // programs of other families are a person's, on the Desktop alone (blueprint 2.9)
        for a in APPS.iter().filter(|a| !a.cmd.starts_with("wine ") && a.cmd != "phai-universal") {
            let s = SERVER_APPS.iter().find(|s| s.cmd == a.cmd).unwrap_or_else(|| panic!("{} is not on the Server", a.th));
            assert_eq!((s.th, s.en, s.icon), (a.th, a.en, a.icon));
        }
        let (mine, services) = (listed_among(&SERVER_APPS, false), services_among(&SERVER_APPS));
        assert_eq!(services.len(), 16);
        assert!(mine.iter().all(|i| !services.contains(i)));
        assert!(mine.iter().any(|&i| SERVER_APPS[i].cmd == "services"), "the way to the other panel");
        // what is in neither is an action of the panel's bottom row, or the installer
        for (i, a) in SERVER_APPS.iter().enumerate() {
            assert!(mine.contains(&i) || services.contains(&i) || matches!(a.cmd, "programs" | "lock" | "logout" | "setup"), "{}", a.th);
        }
        // the Desktop has no such panel: its one program of that kind, the network cards', is among the machine's
        assert_eq!(APPS.iter().filter(|a| is_service(a.cmd)).map(|a| a.cmd).collect::<Vec<_>>(), ["phai-roles net"]);
        assert!(APPS.iter().all(|a| a.cmd != "services"));
        assert!(listed_among(&APPS, false).iter().any(|&i| APPS[i].cmd == "phai-roles net"));
    }

    /// The edition's programs (จัดการเซิร์ฟเวอร์'s pages are its form's: server_manager.rs' tests).
    #[test]
    fn the_server_manager() {
        // (the edition itself is a switch for the whole program; tests run side by side, so the
        // lists are checked as they are)
        assert_eq!((apps_for(true)[0].cmd, apps_for(true)[1].cmd, SERVER_DESK_ICONS.len()), ("programs", "settings", 4), "ไผ่ first, then แผงควบคุม");
        assert_eq!(SERVER_DESK_ICONS[3].cmd, "setup", "the installer last, hidden once installed");
        assert!(!apps_for(true).iter().any(|a| a.cmd.contains("libreoffice") || a.cmd == "firefox"), "none of its own: they come when installed, from เพิ่มบริการ");
        assert_eq!((apps_for(false)[0].cmd, apps_for(false)[1].cmd, apps_for(false)[2].cmd), ("programs", "settings", "phai-files"));
    }

    /// A window fades where it stands: whole at 0, gone at 1, half way at 0.5, never back up.
    #[test]
    fn windows_fade_where_they_stand() {
        assert_eq!((fading(0.0), fading(0.5), fading(1.0)), (1.0, 0.5, 0.0));
        let steps: Vec<f32> = (0..=20).map(|k| fading(k as f32 / 20.0)).collect();
        assert!(steps.windows(2).all(|w| w[1] <= w[0]), "{steps:?}");
        assert!(fading(0.1) > 0.95 && fading(0.9) < 0.05, "slow at the start and at the end");
    }

    /// The genie: at 0 the window as it is, at 1 nothing; half way it has left the window's top
    /// and is narrower near the tile.
    #[test]
    fn the_genie_pours_into_the_tile() {
        let (pw, ph) = (40usize, 30usize);
        let pic = vec![0xff11_aa33u32; pw * ph];
        let (from, tile) = (Rect::new(20, 10, 40, 30), Rect::new(70, 150, 10, 10));
        let draw = |t: f32| {
            let mut c = Canvas::new(120, 170);
            c.genie(&pic, pw, ph, from, tile, t);
            c
        };
        let c0 = draw(0.0);
        assert_eq!(c0.px[25 * 120 + 40] & 0xff_ffff, 0x11_aa33, "the window itself");
        assert_eq!(c0.px[100 * 120 + 75], 0, "nothing below it yet");
        assert!(draw(1.0).px.iter().all(|&p| p == 0), "gone into the tile");
        let mid = draw(0.7);
        assert_eq!(mid.px[12 * 120 + 40], 0, "its top has left the window");
        let row_width = |c: &Canvas, y: usize| c.px[y * 120..(y + 1) * 120].iter().filter(|&&p| p != 0).count();
        let rows: Vec<usize> = (0..170).filter(|&y| row_width(&mid, y) > 0).collect();
        assert!(!rows.is_empty());
        assert!(row_width(&mid, *rows.last().unwrap()) < row_width(&mid, rows[0]), "narrower toward the tile");
        // one move: something moves at every step, and nothing goes back
        let steps: Vec<(f32, f32)> = (0..=30).map(|k| crate::canvas::pour(k as f32 / 30.0)).collect();
        assert_eq!((steps[0], steps[30]), ((0.0, 0.0), (1.0, 1.0)));
        assert!(steps.windows(2).all(|w| w[1].0 >= w[0].0 && w[1].1 >= w[0].1 && w[1].0 + w[1].1 > w[0].0 + w[0].1 + 0.003), "{steps:?}");
        // squeezed, a picture of black and white threads is grey, not one or the other
        let threads: Vec<u32> = (0..400 * 300).map(|i| if i % 2 == 0 { 0xff00_0000 } else { 0xffff_ffff }).collect();
        let mut g = Canvas::new(500, 700);
        g.genie(&threads, 400, 300, Rect::new(20, 10, 400, 300), Rect::new(300, 640, 48, 48), 0.8);
        let low: Vec<u32> = g.px[500 * 600..].iter().filter(|&&p| p >> 24 == 255).map(|p| p & 0xFF).collect();
        let grey = low.iter().filter(|&&p| (30..=225).contains(&p)).count();
        assert!(low.len() > 500 && grey * 5 > low.len() * 2, "{grey} of {}: picked from, none would be", low.len());
        // a window's own picture put back where it was taken from, at every scale and hanging over the edge: nothing changes
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            for at in [Rect::new(100, 60, 320, 200), Rect::new(-40, 300, 301, 177), Rect::new(500, 11, 300, 90)] {
                let mut c = Canvas::scaled(800, 600, scale);
                for (i, p) in c.px.iter_mut().enumerate() {
                    *p = 0xff00_0000 | (i as u32).wrapping_mul(2_654_435_761) >> 8;
                }
                let was = c.px.clone();
                let (pic, w, h) = c.snapshot(at, 0.0);
                let from = c.shown(at);
                c.genie(&pic, w, h, from, Rect::new(200, 280, 20, 20), 0.0);
                let other = c.px.iter().zip(&was).filter(|(a, b)| a != b).count();
                assert_eq!(other, 0, "{scale} {at:?}: {w} x {h} for {from:?}");
            }
        }
        // a tile above (a desktop icon): the same, upward
        let (low, icon) = (Rect::new(20, 100, 40, 30), Rect::new(5, 5, 10, 10));
        let mut up0 = Canvas::new(120, 170);
        up0.genie(&pic, pw, ph, low, icon, 0.0);
        assert_eq!(up0.px[115 * 120 + 40] & 0xff_ffff, 0x11_aa33, "the window itself");
        let mut upm = Canvas::new(120, 170);
        upm.genie(&pic, pw, ph, low, icon, 0.7);
        let rows: Vec<usize> = (0..170).filter(|&y| row_width(&upm, y) > 0).collect();
        assert!(rows[0] < 100, "it rises toward the icon: {rows:?}");
        assert!(row_width(&upm, rows[0]) < row_width(&upm, *rows.last().unwrap()), "narrower toward the icon");
    }

    /// The installer's person page: every field and button inside the window, and what is wrong
    /// named in Thai with the field to go back to, until it is all right.
    #[test]
    fn the_persons_page() {
        use crate::setup::controls as setup_controls;
        // the window's inside as main.rs's `content` gives it (SETUP_W x SETUP_H, under its title)
        let r = Rect::new(100, 100, SETUP_W, SETUP_H);
        let mut s = Setup { page: 4, ..Setup::default() };
        let ctl = setup_controls(r, &s);
        // five fields (the machine's name last), back, install, and the two passwords' eyes (found
        // first: inside their fields)
        assert_eq!(ctl.len(), 9, "{ctl:?}");
        let last = ctl.iter().find(|(_, k)| *k == Ctl::Field(MACHINE_FIELD)).unwrap().0;
        let back = ctl.iter().find(|(_, k)| *k == Ctl::Back).unwrap().0;
        assert!(last.bottom() + 8 <= back.y, "the last field above the buttons: {last:?} {back:?}");
        let eye = ctl.iter().find(|(_, k)| *k == Ctl::Eye).unwrap().0;
        assert_eq!(ctl.iter().find(|(b, _)| b.contains(eye.x + 4, eye.y + 4)).map(|(_, k)| *k), Some(Ctl::Eye), "a click on the eye is the eye's");
        let f2 = ctl.iter().find(|(_, k)| *k == Ctl::Field(2)).unwrap().0;
        assert!(f2.contains(eye.x, eye.y) && f2.contains(eye.right() - 1, eye.bottom() - 1), "inside the password field");
        assert!(ctl.iter().all(|(b, _)| b.x >= r.x && b.right() <= r.right() && b.y >= r.y && b.bottom() <= r.bottom()), "{ctl:?}");
        assert_eq!(s.person_problem().map(|p| p.0), Some(0));
        s.full_name = "สมชาย ใจดี".into();
        assert_eq!(s.person_problem().map(|p| p.0), Some(1));
        s.login = "root".into();
        assert_eq!(s.person_problem().map(|p| p.0), Some(1), "never root");
        s.login = "somchai".into();
        assert_eq!(s.person_problem().map(|p| p.0), Some(2));
        s.password = "ไผ่ไผ่".into();
        s.again = "ไผ่".into();
        assert_eq!(s.person_problem(), Some((3, "รหัสผ่านสองช่องไม่ตรงกัน")));
        s.again = "ไผ่ไผ่".into();
        assert_eq!(s.person_problem(), None);
        s.forget_password();
        assert!(s.password.is_empty() && s.again.is_empty());
        // Phai already on a disk: two buttons in the window
        let five = setup_controls(r, &Setup { page: 5, ..Setup::default() });
        assert_eq!(five.iter().map(|(_, k)| *k).collect::<Vec<_>>(), vec![Ctl::Reinstall, Ctl::Restart]);
        assert!(five.iter().all(|(b, _)| b.x >= r.x && b.right() <= r.right() && b.bottom() <= r.bottom()));
    }

    /// The machine's name, and the world's time zones.
    #[test]
    fn the_machine_s_name_and_the_zones() {
        let mut s = Setup { page: 6, ..Setup::default() };
        assert_eq!(s.machine_problem(), Some("ตั้งชื่อเครื่องก่อน"));
        s.lang = 1;
        assert_eq!(s.machine_problem(), Some("Give the computer a name first"), "in the language chosen");
        for bad in ["-office", "office-", "office_1", "ออฟฟิศ", &"x".repeat(64)] {
            s.machine = bad.into();
            assert!(s.machine_problem().is_some(), "{bad}");
        }
        s.machine = "office-1".into();
        assert_eq!(s.machine_problem(), None);
        // every zone is a name of the tz database, Thailand's first; none twice
        assert_eq!(ZONES[0].0, "Asia/Bangkok");
        for (i, (tz, th, en)) in ZONES.iter().enumerate() {
            assert!(phai_install::answers::parse(&format!("disk = /dev/sda
erase = yes
timezone = {tz}
")).is_ok(), "{tz}");
            assert!(!th.is_empty() && !en.is_empty() && !en.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c)), "{en}");
            assert!(!ZONES[i + 1..].iter().any(|z| z.0 == *tz), "{tz} twice");
        }
        // the language is kept with the system's settings, Thai unless English was chosen
        assert_eq!(Settings::default().language, 0);
        let en = Settings { language: 1, ..Settings::default() };
        assert_eq!(Settings::parse(&en.to_text()).language, 1);
        assert_eq!(Settings::parse("language = th
").language, 0);
        assert_eq!(Settings::parse("language = klingon
").language, 0, "anything else is Thai");
    }

    /// A maximized window: the whole width, from under the menu bar to the top of the dock, or to
    /// the screen's bottom when the dock hides for it; snapped zones stay above the dock.
    /// A window against both sides of the screen has square corners, one on its way there smaller and smaller ones; a half of the
    /// screen, a window in the middle and one drawn partly past a side keep theirs.
    #[test]
    fn corners_go_as_a_window_reaches_the_sides() {
        let at = |x: i32, w: i32| corner(Rect::new(x, 0, w, 700), 1280);
        assert_eq!((at(0, 1280), at(-3, 1290)), (0.0, 0.0));
        assert_eq!((at(0, 640), at(640, 640), at(200, 600), at(-100, 900)), (FRAME_R, FRAME_R, FRAME_R, FRAME_R));
        let to = frame(maximized_in(1280, 800, true));
        let mut last = FRAME_R;
        for k in 0..=100 {
            let r = morph_rect(Rect::new(300, 200, 500, 400), to, k as f32 / 100.0);
            let c = corner(r, 1280);
            assert!(c <= last, "step {k}");
            last = c;
        }
        assert_eq!(last, 0.0);
    }

    #[test]
    fn maximized_fills_the_screen() {
        let m = maximized_in(1280, 800, false);
        assert_eq!((m.x, m.y, m.w), (0, menubar_h() + title_h(), 1280));
        assert_eq!(m.bottom(), crate::dock::area(1280, 800).y, "down to the dock's top");
        let m = maximized_in(1280, 800, true);
        assert_eq!((m.y, m.bottom()), (title_h(), 800), "the bar and the dock hidden: the whole screen");
        // the bar on its way down pushes the window before it
        assert_eq!(crate::topbar::pushed(m.y, menubar_h()), title_h());
        assert_eq!(crate::topbar::pushed(m.y, 0), maximized_in(1280, 800, false).y);
        assert_eq!(work_area(1280, 800).bottom(), crate::dock::area(1280, 800).y);
        assert!(dock_hides(), "on by default");
    }

    /// Every window's move lasts half a second at most, one value for all (the owner, 2026-12-21: "เอาสัก
    /// ครึ่งวิ"); with motion off none moves; a morph eases from one place to the other.
    #[test]
    fn every_window_move_is_half_a_second() {
        for a in [Anim::Fade, Anim::Genie, Anim::Morph, Anim::DockSlide] {
            assert!(anim_ms_with(a, true) <= 500 && anim_ms_with(a, true) > 0, "{a:?}");
            assert_eq!(anim_ms_with(a, true), WINDOW_MS, "{a:?}: one value");
            assert_eq!(anim_ms_with(a, false), 0, "{a:?}: motion off");
        }
        let (a, b) = (Rect::new(100, 100, 400, 300), Rect::new(0, 56, 1280, 744));
        let (r0, r1, mid) = (morph_rect(a, b, 0.0), morph_rect(a, b, 1.0), morph_rect(a, b, 0.5));
        assert_eq!((r0.x, r0.y, r0.w, r0.h), (100, 100, 400, 300));
        assert_eq!((r1.x, r1.y, r1.w, r1.h), (0, 56, 1280, 744));
        assert!(mid.w > 400 && mid.w < 1280 && mid.x < 100 && mid.x > 0);
        let r = morph_rect(a, b, f32::NAN.max(2.0));
        assert_eq!(r.w, 1280, "past the end stays at the end");
        // the settings: on by default, written only when off
        let s = Settings::default();
        assert!(s.dock_hide && s.motion);
        assert!(!s.to_text().contains("dock_hide") && !s.to_text().contains("motion"));
        // the second screen: the same picture until chosen otherwise
        assert!(!s.wide && !s.to_text().contains("second"));
        assert!(Settings::parse(&Settings { wide: true, ..Settings::default() }.to_text()).wide);
        let off = Settings::parse(&Settings { dock_hide: false, motion: false, ..Settings::default() }.to_text());
        assert!(!off.dock_hide && !off.motion);
    }

    /// Snap's zones: halves meet and fill the work area; the edges and corners; the menu inside
    /// the screen with every zone of every layout.
    #[test]
    fn snap_zones() {
        let (l, r) = (zone_outer(1280, 800, (0, 0, 6, 12)), zone_outer(1280, 800, (6, 0, 6, 12)));
        let m = work_area(1280, 800);
        assert_eq!((l.x, l.right(), r.x, r.right()), (0, 640, 640, 1280));
        assert_eq!((l.y, l.bottom()), (menubar_h(), m.bottom()), "from the menu bar to the dock's top");
        assert_eq!(zone_rect(1280, 800, (0, 0, 6, 12)).y, menubar_h() + title_h());
        let q = zone_outer(1280, 800, (6, 6, 6, 6));
        assert_eq!((q.right(), q.bottom()), (1280, m.bottom()));
        assert_eq!(edge_zone(0, 400, 1280, 800), Some((0, 0, 6, 12)));
        assert_eq!(edge_zone(1279, 400, 1280, 800), Some((6, 0, 6, 12)));
        assert_eq!(edge_zone(0, 40, 1280, 800), Some((0, 0, 6, 6)), "the top left corner: a quarter");
        assert_eq!(edge_zone(1279, 700, 1280, 800), Some((6, 6, 6, 6)));
        assert_eq!(edge_zone(600, 0, 1280, 800), Some((0, 0, 12, 12)), "the top: the whole area");
        assert_eq!(edge_zone(600, 400, 1280, 800), None);
    }

    /// The text size: kept in desktop.conf (only when not Phai's own), out of range is Phai's own;
    /// what holds words grows with them. (The size is one for the whole program: tests running side
    /// by side see 13 again at the end.)
    #[test]
    fn the_text_size() {
        let s = Settings::parse("text_size = 18
");
        assert_eq!(s.text_px, 18);
        assert!(s.to_text().contains("text_size = 18"));
        assert_eq!(Settings::parse("text_size = 40
").text_px, TEXT_DEFAULT);
        assert!(!Settings::default().to_text().contains("text_size"));
        assert_eq!((tx(28), menubar_h()), (28, 28), "Phai's own size: nothing moves");
    }

    /// One bamboo in the dock: ไผ่ (the programs) only.
    #[test]
    fn one_bamboo_in_the_dock() {
        let icons: Vec<&str> = apps_for(false)[..dock_apps()].iter().map(|a| a.icon).collect();
        assert_eq!(icons.iter().filter(|i| **i == "help").count(), 1, "{icons:?}");
    }

    /// The dock (dock.phf) with `apps` pinned tiles and `wins` others, as phai-surface places it.
    struct TestDock {
        dock: Rect,
        apps: Vec<Rect>,
        wins: Vec<Rect>,
        live: phai_surface::Live,
        size: (i32, i32),
    }

    fn dock(w: i32, h: i32, apps: usize, wins: usize) -> TestDock {
        use crate::dock::{place, Tile};
        let items = (0..apps + wins).map(|i| phai_surface::dock::Item::new(format!("t{i}"), "")).collect();
        let mut live = phai_surface::Live::default();
        live.docks.insert(crate::dock::ID.into(), phai_surface::dock::Dock { items, programs: apps });
        let apps = (0..).map_while(|k| place(&live, w, h, Tile::App(k))).collect();
        let wins = (0..).map_while(|k| place(&live, w, h, Tile::Win(k))).collect();
        TestDock { dock: crate::dock::bar(&live, w, h), apps, wins, live, size: (w, h) }
    }

    fn dock_slot(d: &TestDock, x: i32) -> Option<usize> {
        crate::dock::slot(&d.live, d.size.0, d.size.1, x)
    }

    #[test]
    fn the_dock_is_in_the_middle() {
        let d = dock(1280, 800, 7, 2);
        assert_eq!(d.dock.x + d.dock.w / 2, 640);
        assert_eq!(d.dock.bottom(), 800 - DOCK_GAP);
        assert!(d.wins[0].x > d.apps[6].right() + 10);
        // more windows open than fit (seventeen seen on the VM, 2026-12-03, with eight programs then; the
        // dock has three since 2026-12-14): the dock still fits the screen, the rest in the program panel
        let d = dock(1280, 800, dock_apps(), 40);
        assert!(d.dock.x >= 20 && d.dock.right() <= 1260, "{:?}", d.dock);
        assert!(d.wins.len() < 40);
    }

    #[test]
    fn a_screenshot_is_named_by_its_thai_time() {
        // 2026-12-04 00:55:12 UTC is 07:55:12 in Thailand, 2569 in the Thai year
        assert_eq!(shot_name(1_796_345_712), "ภาพหน้าจอ 2569-12-04 07.55.12.png");
    }

    /// A program asked to be opened: one the edition has, never an action, a command line or another's.
    #[test]
    fn programs_asked_to_be_opened() {
        assert_eq!(open_asked("open\tphai-files\n", true), Some("phai-files"));
        assert!(restart_asked("restart\n") && restart_asked("restart"));
        assert!(!restart_asked("restart\tnow\n") && !restart_asked("reboot\n") && !restart_asked("") && !restart_asked("open\trestart\n"));
        assert_eq!(open_asked("open\tphai-roles dns\n", true), Some("phai-roles dns"));
        assert_eq!(open_asked("open\tphai-roles dns", false), None, "the Desktop has no roles");
        assert_eq!(open_asked("open\tphai-roles net", false), Some("phai-roles net"));
        for cmd in ["admin-terminal", "logout", "lock", "setup", "screenshot", "record", "programs", "/bin/sh", "phai-files /etc", "phai-files\t/etc", ""] {
            assert_eq!(open_asked(&format!("open\t{cmd}"), true), None, "{cmd}");
            assert_eq!(open_asked(&format!("open\t{cmd}"), false), None, "{cmd}");
        }
        // every name the software centre asks by is a program of that edition (its own test lists them)
        for (server, cmds) in [(true, &["settings", "server-manager", "phai-files", "phai-notes", "phai-view", "phai-music", "phai-player", "phai-calc", "phai-font-manager", "phai-help", "users", "admin-keys", "phai-roles print", "phai-roles web", "phai-roles sql", "phai-roles mail", "phai-roles desk", "phai-roles dns", "phai-roles dhcp", "phai-roles vpn", "phai-roles fw", "phai-roles ssh", "phai-roles time", "phai-roles cron"][..]), (false, &["settings", "phai-files", "phai-notes", "phai-view", "phai-music", "phai-player", "phai-calc", "phai-font-manager", "phai-help", "users", "phai-keys", "phai-universal"][..])] {
            for c in cmds {
                assert_eq!(open_asked(&format!("open\t{c}"), server), Some(*c), "server {server}");
            }
        }
    }

    /// Trying from a stick (ลองใช้ก่อน) takes the desktop's own scale, not the installer's: on QEMU's
    /// 2032 x 1422 the installer's is 225 % (903 x 632 units, ไฟล์'s 940 would not fit).
    /// A frame for each refresh of the screen: 90 Hz every 11.1 ms, 60 Hz every 16.7, none said: 60.
    /// The refresh chosen, written and read back; a word not a rate is the screen's own.
    /// A program's request for the owner's password: only the known ones, with sound paths.
    #[test]
    fn requests_for_the_owner() {
        assert_eq!(OwnerAsk::parse("files\t/etc\n"), Some(OwnerAsk::Files("/etc".into())));
        assert_eq!(OwnerAsk::parse("notes\t/etc/hosts\t/run/user/1000/draft"), Some(OwnerAsk::Notes("/etc/hosts".into(), Some("/run/user/1000/draft".into()))));
        assert_eq!(OwnerAsk::parse("share\t/srv/งาน ออฟฟิศ"), Some(OwnerAsk::Share("/srv/งาน ออฟฟิศ".into())), "a space and Thai in a path");
        assert_eq!(OwnerAsk::parse("files\tetc"), None, "not absolute");
        assert_eq!(OwnerAsk::parse("files\t/home/../etc"), None, "no ..");
        assert_eq!(OwnerAsk::parse("run\t/bin/sh"), None, "not a request Phai knows");
        assert_eq!(OwnerAsk::parse("files\t/etc\textra\tmore"), None);
        assert_eq!(OwnerAsk::parse("notes\t/etc/hosts\trelative"), None, "a draft must be absolute too");
        // fonts (ฟอนต์): a file installed for everyone, a family taken out of the machine's folder only
        assert_eq!(OwnerAsk::parse("font\t/home/rung/ดาวน์โหลด/Kanit-Bold.ttf"), Some(OwnerAsk::Font("/home/rung/ดาวน์โหลด/Kanit-Bold.ttf".into())));
        assert_eq!(OwnerAsk::Font("/home/rung/a.ttf".into()).plan().1, ["phai-font-manager", "--for-all", "/home/rung/a.ttf"]);
        assert_eq!(OwnerAsk::parse("unfont\t/usr/local/share/fonts\tTH Sarabun New"), Some(OwnerAsk::Unfont("TH Sarabun New".into())));
        assert_eq!(OwnerAsk::Unfont("Kanit".into()).plan().1, ["phai-font-manager", "--remove-for-all", "Kanit"]);
        assert!(OwnerAsk::Unfont("Kanit".into()).plan().0.contains("Kanit"));
        // the file's name alone, a long one cut in the middle, so the window's line fits
        assert_eq!(OwnerAsk::Font("/home/rung/ดาวน์โหลด/Kanit-Bold.ttf".into()).plan().0, "ติดตั้งฟอนต์ Kanit-Bold.ttf ให้ทุกคน");
        let long = OwnerAsk::Font(format!("/home/rung/{}.ttf", "ก".repeat(300))).plan().0;
        assert!(long.chars().count() <= 50 && long.contains('…') && long.contains(".ttf"), "{long}");
        assert!(OwnerAsk::Font("/a.ttf".into()).only() && OwnerAsk::Unfont("A".into()).only() && OwnerAsk::Share("/srv/a".into()).only());
        assert!(!OwnerAsk::Files("/etc".into()).only() && !OwnerAsk::Notes("/etc/hosts".into(), None).only());
        assert_eq!(OwnerAsk::parse("unfont\t/usr/share/fonts\tSarabun"), None, "never the CD's own folder");
        assert_eq!(OwnerAsk::parse("unfont\t/usr/local/share/fonts"), None, "a family must be named");
        assert_eq!(OwnerAsk::parse("unfont\t/usr/local/share/fonts\t  "), None);
        assert_eq!(OwnerAsk::parse(&format!("unfont\t/usr/local/share/fonts\t{}", "ก".repeat(200))), None, "a name too long");
        assert_eq!(OwnerAsk::parse("font\tKanit.ttf"), None, "not absolute");
        let (what, argv) = OwnerAsk::Share("/srv/งาน".into()).plan();
        assert_eq!((what.as_str(), argv), ("แชร์โฟลเดอร์ /srv/งาน", vec!["phai-files".to_string(), "--share".into(), "/srv/งาน".into()]));
        // the whole path is named: /etc/shadow is never shown as "shadow" (the audit's 13)
        assert_eq!(OwnerAsk::Notes("/etc/shadow".into(), None).plan().0, "แก้ /etc/shadow ไฟล์ของระบบ");
        assert_eq!(OwnerAsk::Files("/home/rung/shadow".into()).plan().0, "เปิด /home/rung/shadow ในฐานะผู้ดูแลเครื่อง");
        assert_eq!(OwnerAsk::Notes("/etc/hosts".into(), Some("/d".into())).plan().1, vec!["phai-notes".to_string(), "/etc/hosts".into(), "--draft".into(), "/d".into()]);
    }

    /// A long path keeps where it starts and the file's name; nothing longer than asked.
    #[test]
    fn a_long_path_is_shortened_in_the_middle() {
        assert_eq!(short_path("/etc/shadow", 44), "/etc/shadow");
        let p = "/home/rung/เอกสาร/งาน/ปี 2569/ไตรมาส 4/ลูกค้า/รายงาน.txt";
        let s = short_path(p, 44);
        assert!(s.starts_with("/home/rung/…/") && s.ends_with("/รายงาน.txt"), "{s}");
        assert!(s.chars().count() <= 44);
        let deep = format!("/home/{}/etc/shadow", "a/".repeat(40));
        assert_eq!(short_path(&deep, 44), "/home/a/…/etc/shadow");
        let long_name = format!("/srv/{}.txt", "ก".repeat(100));
        let s = short_path(&long_name, 44);
        assert!(s.starts_with("/srv/") && s.ends_with("ก.txt") && s.contains('…') && s.chars().count() <= 44, "{s}");
        assert!(short_path(&format!("/{}", "x".repeat(100)), 20).chars().count() <= 20);
    }

    #[test]
    fn a_refresh_chosen() {
        let s = Settings::parse("refresh = 60");
        assert_eq!(s.refresh, Some(60));
        assert_eq!(Settings::parse(&s.to_text()).refresh, Some(60));
        assert_eq!(Settings::parse("refresh = 60 Hz").refresh, Some(60));
        assert_eq!(Settings::parse("refresh = fast").refresh, None);
        assert_eq!(Settings::parse("refresh = 5").refresh, None);
        assert!(!Settings::default().to_text().contains("refresh"));
    }

    #[test]
    fn frames_follow_the_screen() {
        assert_eq!(frame_interval(90).as_micros(), 11_111);
        // a real screen: a quick one after a rest, then a refresh apart each; never the clock's way
        let us = std::time::Duration::from_micros;
        let mut p = Pace::default();
        for i in 0..1000 {
            p.drew(us(if i % 3 == 0 { 2_000 } else { 16_600 }), 60);
        }
        assert!(!p.by_clock());
        // a virtual one's flips done at once: the clock's way from the third, and it stays so
        for _ in 0..3 {
            p.drew(us(4_500), 60);
        }
        assert!(p.by_clock());
        p.drew(us(16_600), 60);
        assert!(p.by_clock());
        assert_eq!(frame_interval(60).as_micros(), 16_666);
        assert_eq!(frame_interval(0), frame_interval(60));
        assert_eq!(frame_interval(1000), frame_interval(240), "an odd number kept within 240");
        // a program waiting for its frame callback on a quiet screen
        let ms = std::time::Duration::from_millis;
        assert_eq!(frames_due_in(false, ms(900), 60, false), None, "none waits: nothing wakes the display");
        // the loop's sleep: with the screen dark it always rests, whatever waits
        let lit = Rest { interval: frame_interval(60), flips: true, ..Default::default() };
        assert_eq!(rest_ms(&lit), 250);
        assert_eq!(rest_ms(&Rest { wants: true, ..lit }), 0, "the flip is done: the next frame at once");
        assert_eq!(rest_ms(&Rest { wants: true, flip_pending: true, ..lit }), 33);
        assert_eq!(rest_ms(&Rest { wants: true, flips: false, since_draw: ms(6), ..lit }), 10);
        assert_eq!((rest_ms(&Rest { wind: Some(ms(40)), ..lit }), rest_ms(&Rest { wind: Some(ms(0)), ..lit })), (40, 0));
        for n in 0..64u32 {
            let on = |b: u32| n & (1 << b) != 0;
            let r = Rest { dark: true, wants: on(0), goodbye: on(1), wind: on(2).then_some(ms(0)), flips: on(3), flip_pending: on(4), by_clock: on(5), interval: frame_interval(60), since_draw: ms(900) };
            assert!(rest_ms(&r) >= 20, "{r:?}");
        }
        // a window's edges pulled: the corner, the left edge (outwards is wider), never too small
        assert_eq!(pulled(10, (400, 300), (30, -20)), (430, 280));
        assert_eq!((pulled(4, (400, 300), (-50, 9)), pulled(5, (400, 300), (900, 900))), ((450, 300), (160, 100)));
        assert_eq!((edge_cursor(4), edge_cursor(6), edge_cursor(77)), ("ew-resize", "nesw-resize", "nwse-resize"));
        assert_eq!(frames_due_in(true, ms(5), 60, false), Some(frame_interval(60) - ms(5)));
        assert_eq!(frames_due_in(true, ms(300), 60, false), Some(ms(0)), "late: at once");
        assert_eq!(frames_due_in(true, ms(300), 60, true), Some(ms(700)), "the screen dark: once a second");
    }

    #[test]
    fn trying_takes_the_desktop_s_scale() {
        assert_eq!(start_scale(true, None, 2032, 1422, 0), 225, "installing: the installer fills the screen");
        let pct = start_scale(false, None, 2032, 1422, 0) as u32;
        assert!(2032 * 100 / pct >= 1280 && 1422 * 100 / pct >= 800, "the desktop: room for ไฟล์ and more ({pct} %)");
    }

    /// เพิ่มบริการ says what each role is for when it comes on, and what turning it off costs.
    #[test]
    fn each_roles_own_words() {
        assert_eq!(SERVER_ROLES.len(), SERVER_ROLE_NAMES.len());
        let mail = SERVER_ROLE_NAMES.iter().position(|n| *n == "mail").unwrap();
        assert!(role_on_words("mail", SERVER_ROLES[mail].0).contains("กล่องเมล"));
        assert!(role_off_ask("mail", SERVER_ROLES[mail].0).contains("เมลที่มีอยู่ยังเก็บไว้"));
        assert!(!role_on_words("web", "เว็บเซิร์ฟเวอร์").contains("โฟลเดอร์"), "the shared folders' words are theirs");
        assert!(role_on_words("files", "แชร์ไฟล์").contains("โฟลเดอร์"));
        assert!(role_is_programs("apps") && !role_is_programs("web"));
        assert!(role_on_words("apps", "").contains("กำลังติดตั้ง") && role_off_ask("apps", "").contains("ยืนยันถอน"));
    }

    #[test]
    fn windows_group_by_program() {
        let calc = app_index("phai-calc").unwrap();
        assert_eq!(owner("phai-calc", "เครื่องคิดเลข"), Owner::App(calc), "Phai's own calculator (phai-app's app id)");
        assert_eq!(owner("phai-files", "เอกสาร"), Owner::App(app_index("phai-files").unwrap()), "ไฟล์, phai-app's app id");
        // Wine's file manager is one of the programs only where Wine is installed (off the CDs since 2026-12-14)
        match app_index("wine winefile") {
            Some(i) => assert_eq!(owner("winefile.exe", "Wine File Manager"), Owner::App(i)),
            None => assert_eq!(owner("winefile.exe", "Wine File Manager"), Owner::Other("winefile.exe".into())),
        }
        assert_eq!(owner("org.mozilla.firefox", "x"), Owner::Other("org.mozilla.firefox".into()), "not one of Phai's programs");
        assert_eq!(owner("", "weston-flower"), Owner::Other("weston-flower".into()));
        assert_eq!(owner("phai-users", "ผู้ใช้"), Owner::App(app_index("users").unwrap()), "ผู้ใช้ (phai-app's app id)");
        assert_eq!(apps_for(true).iter().filter(|a| a.cmd.starts_with("phai-roles ")).count(), 15, "Phai DHCP, Phai DNS, Phai Web, Phai SQL, Phai Mail, Phai VPN, Phai Print, Phai Certificates, Phai Desk Centre, Phai Network, Phai Firewall, Phai Clock, Phai SSH, Phai Schedule and Phai Directory on the Server");
        assert!(OWNERS.iter().filter(|o| o.1.starts_with("phai-roles ")).all(|o| apps_for(true).iter().any(|a| a.cmd == o.1)), "each role window finds its program");
        // three windows of a program not in the list, two files windows (in the dock), the guide:
        // two tiles after the dock's own
        let foot = owner("", "weston-flower");
        let files = owner("phai-files", "a");
        // (a program past the dock's first ones: the guide)
        let help = Owner::App(app_index("phai-help").unwrap());
        assert!(app_index("phai-help").unwrap() >= dock_apps());
        let v = vec![foot.clone(), files.clone(), foot.clone(), help.clone(), files, foot.clone()];
        assert_eq!(extras(&v), vec![foot, help]);
    }

    /// Moving a tile along the dock (the owner, 2026-12-07: "dock move ได้ด้วย"): ไผ่ never moves
    /// and nothing goes before it; out of range, nothing changes.
    #[test]
    fn the_dock_moves() {
        let v: Vec<String> = ["programs", "a", "b", "c", "d"].iter().map(|c| c.to_string()).collect();
        let m = |f, t| pins_moved(&v, f, t).join(",");
        assert_eq!(m(1, 3), "programs,b,c,a,d");
        assert_eq!(m(4, 1), "programs,d,a,b,c");
        assert_eq!(m(3, 0), "programs,c,a,b,d", "not before ไผ่");
        assert_eq!(m(0, 3), "programs,a,b,c,d", "ไผ่ stays");
        assert_eq!(m(2, 99), "programs,a,c,d,b", "past the end: last");
        assert_eq!(m(9, 1), "programs,a,b,c,d");
        assert_eq!(pins_moved(&[], 1, 0), Vec::<String>::new());
        let d = dock(1280, 800, 5, 2);
        assert_eq!(dock_slot(&d, d.apps[0].x), Some(1), "ไผ่'s place is its own");
        assert_eq!(dock_slot(&d, d.apps[3].x + 20), Some(3));
        assert_eq!(dock_slot(&d, 5000), Some(4), "past the end: the last");
        assert_eq!(dock_slot(&dock(1280, 800, 1, 0), 640), None);
    }

    /// Pinning and unpinning (the owner, 2026-12-07): ไผ่ always first and never unpinned, each
    /// program once, programs gone left out, at most MAX_PINS, kept in desktop.conf by command.
    #[test]
    fn the_docks_pins() {
        let list = apps_for(false);
        let s = |v: &[&str]| v.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        assert_eq!(pins_among(list, None, DOCK_APPS), (0..DOCK_APPS).collect::<Vec<_>>(), "the edition's own");
        assert_eq!(pins_among(apps_for(true), None, 5), vec![0, 1, 2, 3, 4]);
        // ไผ่ unpinned by a hand-written file, a program twice, one no longer installed
        let p = pins_among(list, Some(&s(&["foot", "phai-calc", "foot", "gone-program", "phai-files"])), DOCK_APPS);
        let cmds: Vec<&str> = p.iter().map(|&i| list[i].cmd).collect();
        assert_eq!(cmds, ["programs", "foot", "phai-calc", "phai-files"]);
        // mpv pinned before วิดีโอไผ่ came: วิดีโอไผ่ in its place
        let p = pins_among(list, Some(&s(&["mpv --player-operation-mode=pseudo-gui", "phai-player"])), DOCK_APPS);
        assert_eq!(p.iter().map(|&i| list[i].cmd).collect::<Vec<_>>(), ["programs", "phai-player"], "once");
        // ฟอนต์ pinned by its name before 2026-12-18 (phai-fonts): the same tile by its new name, once
        let p = pins_among(list, Some(&s(&["phai-fonts", "phai-font-manager"])), DOCK_APPS);
        assert_eq!(p.iter().map(|&i| list[i].cmd).collect::<Vec<_>>(), ["programs", "phai-font-manager"], "once");
        assert_eq!(pins_among(list, Some(&[]), DOCK_APPS), vec![0], "ไผ่ alone");
        assert!(pins_among(&[], None, DOCK_APPS).is_empty());
        let many: Vec<String> = list.iter().map(|a| a.cmd.to_string()).cycle().take(5000).collect();
        assert!(pins_among(list, Some(&many), DOCK_APPS).len() <= MAX_PINS.min(list.len()));
        // desktop.conf: a line each, in order, a command with '=' and ',' kept whole
        let mut st = Settings::default();
        st.dock = Some(s(&["phai-files", "mpv --player-operation-mode=pseudo-gui", "phai-win run a,b.app"]));
        let back = Settings::parse(&st.to_text());
        assert_eq!(back.dock, Some(s(&["programs", "phai-files", "mpv --player-operation-mode=pseudo-gui", "phai-win run a,b.app"])));
        st.dock = Some(vec![]);
        assert_eq!(Settings::parse(&st.to_text()).dock, Some(s(&["programs"])), "ไผ่ alone is still written");
        let lines: String = (0..10_000).map(|i| format!("dock = p{i}\n")).collect();
        assert_eq!(Settings::parse(&lines).dock.map(|d| d.len()), Some(MAX_PINS));
        // more pinned than the screen holds: the dock never wider than the screen
        let d = dock(640, 480, MAX_PINS, 5);
        assert!(d.dock.right() <= 640 && d.dock.x >= 0 && d.apps.len() < MAX_PINS && d.wins.is_empty(), "{:?}", d.dock);
    }

    #[test]
    fn settings_round_trip_with_defaults() {
        let d = Settings::default();
        assert_eq!((d.thai_layout, d.wine_wayland), (0, true), "Kedmanee, Wine on Phai's screen");
        assert_eq!(Settings::parse(&d.to_text()), d);
        let p = Settings::parse("thai_layout = pattachote\nwine_wayland = no\nupdate_look = no\nunknown = 1\n");
        assert_eq!((p.thai_layout, p.wine_wayland, p.update_look), (1, false, false));
        assert!(d.update_look && !Settings::parse(&p.to_text()).update_look, "on by itself; off is kept");
        assert_eq!(Settings::parse(""), d, "nothing written: the defaults");
        // windows fade in and out by default; the genie only when chosen
        assert!(!d.genie && d.to_text().contains("windows = fade"));
        let g = Settings::parse("windows = genie\n");
        assert!(g.genie && Settings::parse("windows = pour\n").genie);
        assert!(g.to_text().contains("windows = pour") && Settings::parse(&g.to_text()).genie);
        // the screen's size: none written by default (the screen's own best), else kept
        assert!(d.screen.is_none() && !d.to_text().contains("screen"));
        let s = Settings { screen: Some((1920, 1080)), ..Settings::default() };
        assert!(s.to_text().contains("screen = 1920x1080"));
        assert_eq!(Settings::parse(&s.to_text()).screen, Some((1920, 1080)));
        assert_eq!(Settings::parse("screen = big\n").screen, None);
        // the programs' theme (phai-ui's system_theme): none by default; written, it stays through the
        // window's other changes; a word not a name, or too long, is not kept
        assert!(d.theme.is_none() && !d.to_text().contains("theme"));
        let mut t = Settings::parse("theme = light\nthai_layout = pattachote\n");
        assert_eq!(t.theme.as_deref(), Some("light"));
        t.genie = true;
        assert_eq!(Settings::parse(&t.to_text()).theme.as_deref(), Some("light"), "kept when another choice is written");
        assert_eq!(Settings::parse("theme = sunset-2\n").theme.as_deref(), Some("sunset-2"), "a later theme kept as written");
        assert_eq!(Settings::parse("theme = dark mode\n").theme, None);
        assert_eq!(Settings::parse(&format!("theme = {}\n", "a".repeat(33))).theme, None);
    }

    /// The desktop icons' sizes step as Ctrl and the wheel ask and are kept (where they stand:
    /// desktop.rs's `the_desktop_icons_come_out_of_their_form`).
    #[test]
    fn desktop_icons_stay_clear() {
        assert_eq!((icon_step(28, true), icon_step(28, false), icon_step(64, true), icon_step(20, false)), (32, 24, 64, 20));
        let mut st = Settings::default();
        st.icon_px = 64;
        assert_eq!(Settings::parse(&st.to_text()).icon_px, 64);
    }

    /// The program panel (the form programs.phf): inside the screen on every size, standing on
    /// the dock's top edge; every program is in some category.
    #[test]
    fn the_program_panel_fits_the_screen() {
        let l = crate::programs::live("");
        for (w, h) in [(800, 600), (1280, 800), (1920, 1080), (1024, 768)] {
            let r = crate::programs::area(&l, w, h);
            assert!(r.x >= 0 && r.right() <= w && r.y >= menubar_h(), "{w}x{h}: {r:?}");
            assert_eq!(r.bottom(), dock(w, h, dock_apps(), 0).dock.y, "{w}x{h}: standing on the dock's top edge");
        }
        assert_eq!((category("phai-notes"), category("phai-win run a"), category("weston-flower"), category("foot")), (1, 4, 5, 3));
    }

    #[test]
    fn a_programs_line_reads_as_windows_installed_apps() {
        assert_eq!(size_words(300), "1 KB");
        assert_eq!(size_words(820 * 1024), "820 KB");
        assert_eq!(size_words(1_258_291), "1.2 MB");
        assert_eq!(size_words(3_650_722_202), "3.4 GB");
        // 2026-12-05 12:00 in Thailand
        assert_eq!(day_words(1_796_446_800), "5 ธ.ค. 2569");
        assert_eq!(program_line("", "1.21.0", "codeberg.org", Some(1_796_446_800)), "รุ่น 1.21.0 · codeberg.org · 5 ธ.ค. 2569");
        assert_eq!(program_line("โปรแกรม Windows", "", "", Some(0)), "โปรแกรม Windows");
        assert_eq!(program_line("", "", "", None), "");
    }

    #[test]
    fn bands_cover_the_redraw_once() {
        for clip in [Rect::new(0, 0, 1920, 1080), Rect::new(10, 7, 300, 5), Rect::new(0, 0, 50, 1)] {
            for n in 1..6 {
                let b = bands(clip, n);
                assert!(!b.is_empty() && b.len() <= n);
                assert_eq!(b[0].y, clip.y);
                assert_eq!(b.last().unwrap().bottom(), clip.bottom());
                assert!(b.windows(2).all(|p| p[0].bottom() == p[1].y && p[1].h > 0));
                assert!(b.iter().all(|r| r.x == clip.x && r.w == clip.w));
            }
        }
    }

    #[test]
    fn a_window_in_its_room_stays_on_the_screen() {
        for (w, h) in [(800, 600), (1280, 800), (1920, 1080)] {
            let (rw, rh) = window_room(w, h);
            let top = menubar_h() + title_h() + 8;
            assert!(8 + rw <= w - 8 && top + rh <= h - BOTTOM, "{w}x{h}: {rw}x{rh}");
        }
    }

    #[test]
    fn the_scale_follows_the_screens_pixels_per_inch() {
        // the owner's Acer Swift Go 14: 2880 x 1800 on about 302 mm
        assert_eq!(auto_scale(2880, 1800, 302), 200);
        // a 14-inch 1920 x 1080 laptop (309 mm, 158 ppi)
        assert_eq!(auto_scale(1920, 1080, 309), 150);
        // a 24-inch 1080p monitor (531 mm, 92 ppi): 100; a 27-inch 4K one (597 mm, 163 ppi): by its
        // resolution, 225 (1706 x 960 units), larger than its 150 by ppi
        assert_eq!(auto_scale(1920, 1080, 531), 100);
        assert_eq!(auto_scale(3840, 2160, 597), 225);
        // no size, or a wrong one (QEMU's window at 2880 x 1600 said 100 ppi): by its resolution
        assert_eq!(auto_scale(1280, 800, 0), 100);
        assert_eq!(auto_scale(2880, 1600, 731), 175);
        assert_eq!(auto_scale(2880, 1600, 0), 175);
        // never smaller than 1024 x 640 units
        assert_eq!(auto_scale(1600, 900, 200), 125);
        let s = Settings::parse("scale = 150");
        assert_eq!(s.scale, Some(150));
        assert_eq!(Settings::parse(&s.to_text()).scale, Some(150));
        assert_eq!(Settings::parse("scale = 175").scale, Some(175));
        assert_eq!(Settings::parse("scale = 160").scale, None, "only the sizes offered");
    }

    /// Trying Phai from the CD (ลองใช้ก่อน), the program panel has the way back to installing;
    /// on an installed machine it does not.
    #[test]
    fn the_installer_is_in_the_panel_only_from_the_cd() {
        let setup = app_index("setup").expect("the installer is a program");
        assert!(on_this_machine("setup", true) && !on_this_machine("setup", false) && on_this_machine("phai-notes", false), "the installer's icon on the CD's dock only");
        assert!(listed_for(true).contains(&setup));
        assert!(!listed_for(false).contains(&setup));
        assert!(listed_for(true).iter().all(|&i| !matches!(apps()[i].cmd, "lock" | "logout" | "programs")));
    }

    #[test]
    fn the_login_page_of_an_office() {
        // a machine in an office with one person of its own: "someone of the office" last
        let mut l = Login::of(vec![("rung".into(), "รุ่ง".into())], "rung").with_office("phai-server");
        assert_eq!(l.people.len(), 2);
        assert!(l.choosing() && l.step == Step::Password && l.chosen_name() == Some("rung"));
        l.choose(1);
        assert_eq!((l.step, l.who.as_str(), l.chosen_name()), (Step::Name, OTHER_SHOWN, None));
        assert!(l.asks().contains("phai-server"));
        // a name is a-z: Thai is refused with a word, upper case made lower
        assert!(!l.type_char('ก') && l.note.contains("อังกฤษ"));
        for c in "SomChai".chars() {
            assert!(l.type_char(c));
        }
        assert_eq!(l.typed, "somchai");
        assert!(l.note.is_empty());
        l.back();
        assert_eq!(l.typed, "somcha");
        l.type_char('i');
        assert!(l.name_done());
        assert_eq!((l.step, l.who.as_str(), l.chosen_name()), (Step::Password, "somchai", Some("somchai")));
        // the password: Thai is fine, a whole letter goes at a time
        for c in "รหัสผ่าน".chars() {
            l.type_char(c);
        }
        assert_eq!(l.password, "รหัสผ่าน");
        l.back();
        assert_eq!(l.password, "รหัสผ่า", "one letter at a time: น goes");
        l.back();
        l.back();
        assert_eq!(l.password, "รหัส", "ผ goes with its tone mark");
        // nothing typed while the Server is asked
        l.busy = true;
        assert!(!l.type_char('x'));
        l.busy = false;

        // must change: too short, then two that differ, then the same twice
        l.must_change("รหัสเดิม".into());
        assert_eq!((l.step, l.old.as_str()), (Step::New, "รหัสเดิม"));
        l.password = "สั้น".into();
        assert_eq!(l.new_done(), None);
        assert!(l.note.contains("8") && l.step == Step::New);
        l.password = "รหัสใหม่ยาวพอ".into();
        assert_eq!(l.new_done(), None);
        assert_eq!(l.step, Step::Again);
        l.password = "รหัสใหม่ยาวพอ!".into();
        assert_eq!(l.new_done(), None);
        assert_eq!(l.step, Step::New, "two that differ start again");
        for _ in 0..2 {
            l.password = "รหัสใหม่ยาวพอ".into();
            if let Some(n) = l.new_done() {
                assert_eq!(n, "รหัสใหม่ยาวพอ");
            }
        }

        // in an office with no one of its own: straight to the name
        let l = Login::of(vec![], "").with_office("phai-server");
        assert_eq!((l.people.len(), l.step), (1, Step::Name));
        // made twice: still one "someone of the office"
        let l = l.with_office("phai-server");
        assert_eq!(l.people.len(), 1);
        // the phone's code after the password: digits, a recovery code in small letters; away from it, the password again
        let mut l = Login::of(vec![("rung".into(), "รุ่ง".into()), ("noi".into(), "น้อย".into())], "rung");
        l.password = "ไผ่".into();
        l.must_code();
        assert!(l.password.is_empty() && l.asks().contains("6 หลัก"));
        assert!(!l.type_char('ก') && !l.note.is_empty());
        for c in "k7qm-4xnp99999".chars() {
            l.type_char(c);
        }
        assert_eq!((l.code.as_str(), l.note.as_str(), l.password.as_str()), ("K7QM-4XNP999", "", ""));
        l.back();
        assert_eq!(l.code, "K7QM-4XNP99");
        l.code_left();
        assert!(l.step == Step::Password && l.code.is_empty() && l.chosen == 0);
        l.must_code();
        l.choose(1);
        assert_eq!(l.step, Step::Password, "another person: their own password first");
        // the lock screen asks for the password, as before
        let l = Login { locked: true, ..Default::default() };
        assert!(l.asks().contains("ล็อก"));
    }

    #[test]
    fn without_wine_its_entry_is_not_shown() {
        // Wine off the CD (2026-12-14): the entry that opens it goes, nothing else
        let shown: Vec<&str> = APPS.iter().filter(|a| present(a.cmd, false)).map(|a| a.cmd).collect();
        assert_eq!(shown.len(), APPS.len() - 1);
        assert!(!shown.contains(&"wine winefile"));
        assert!(APPS.iter().all(|a| present(a.cmd, true)), "with Wine, all of them");
        // the dock's main three are Phai's own, there with or without Wine
        assert_eq!(APPS[..DOCK_APPS].iter().map(|a| a.cmd).collect::<Vec<_>>(), ["programs", "settings", "phai-files"]);
        assert_eq!(APPS[..DOCK_APPS].iter().filter(|a| present(a.cmd, false)).count(), DOCK_APPS);
        assert!(DESK_ICONS.iter().filter(|d| present(d.cmd, false)).all(|d| d.icon != "saphan"));
    }

    /// The dock after its line (2026-12-14): the programs open from elsewhere first, then the
    /// installed ones, which stay; a tile dropped before the line is a main program, after it goes
    /// back; the order is written and read back the same after a restart.
    #[test]
    fn the_dock_after_its_line() {
        let s = |v: &[&str]| v.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let list: Vec<App> = ["programs", "settings", "phai-files", "phai-calc", "a", "b", "c"].iter().map(|c| App { th: c, en: c, cmd: c, icon: "app" }).collect();
        let pins = [0, 1, 2];
        let installed = [4, 5, 6];
        // installed in the order kept, the newly installed at the end, a pinned one not twice
        assert_eq!(kept_among(&list, &s(&["c", "gone", "a", "c"]), &pins, &installed), vec![5, 6, 4], "b, installed since, first");
        assert_eq!(kept_among(&list, &s(&["phai-calc", "a"]), &pins, &installed), vec![5, 6, 3, 4], "opened once, the calculator stays");
        assert_eq!(kept_among(&list, &s(&["c", "a"]), &[0, 1, 2, 6], &installed), vec![5, 4], "c is a main program now");
        assert_eq!(kept_among(&list, &[], &pins, &[]), Vec::<usize>::new());
        // the calculator closed: it stays, first; one there already keeps its place, a stranger is not kept
        assert_eq!(stays_in(&list, &s(&["a", "b"]), &pins, &[4, 5], "phai-calc"), Some(s(&["phai-calc", "a", "b"])));
        assert_eq!(stays_in(&list, &s(&["a", "phai-calc"]), &pins, &[4], "phai-calc"), Some(s(&["phai-calc", "a"])), "kept but not shown: seen again");
        assert_eq!(stays_in(&list, &s(&["phai-calc", "a"]), &pins, &[3, 4], "phai-calc"), None);
        assert_eq!(stays_in(&list, &[], &pins, &[], "phai-files"), None, "a main program");
        assert_eq!(stays_in(&list, &[], &pins, &[], "x"), None);
        // open: the calculator (from the program panel), b (installed) and a stranger
        let owners = [Owner::App(3), Owner::App(5), Owner::Other("x".into()), Owner::App(3), Owner::App(1)];
        let (after, open) = after_line(&owners, &pins, &[4, 5, 6]);
        assert_eq!(after, vec![Owner::App(3), Owner::Other("x".into()), Owner::App(4), Owner::App(5), Owner::App(6)]);
        assert_eq!(open, 2, "the open ones come first, b stays in its place");
        // dropped: the calculator before the line, between settings and files
        let (p, k) = dropped(&s(&["programs", "settings", "phai-files"]), &s(&["a", "b"]), "phai-calc", true, 2);
        assert_eq!((p.clone(), k.clone()), (s(&["programs", "settings", "phai-calc", "phai-files"]), s(&["a", "b"])));
        // and out again: after the line, where it was let go, and it stays
        assert_eq!(dropped(&p, &k, "phai-calc", false, 1), (s(&["programs", "settings", "phai-files"]), s(&["a", "phai-calc", "b"])));
        // an installed program to the main ones and back among the installed, at its place
        let (p, k) = dropped(&p, &k, "b", true, 9);
        assert_eq!((p.clone(), k.clone()), (s(&["programs", "settings", "phai-calc", "phai-files", "b"]), s(&["a"])));
        assert_eq!(dropped(&p, &k, "b", false, 0).1, s(&["b", "a"]));
        // ไผ่ never moves, nothing goes before it; settings and files may leave
        assert_eq!(dropped(&p, &k, "programs", false, 0).0, p);
        assert_eq!(dropped(&p, &k, "a", true, 0).0[0], "programs");
        assert_eq!(dropped(&p, &k, "settings", false, 0).0, s(&["programs", "phai-calc", "phai-files", "b"]));
        // seven installed, five shown: one carried over the line goes to the left at its place and the sixth comes in; let
        // go back past the last one shown, it is still one of the five
        let seven = s(&["a", "b", "c", "d", "e", "f", "g"]);
        let (p, k) = dropped(&s(&["programs", "settings", "phai-files"]), &seven, "b", true, 3);
        assert_eq!((p.clone(), &k[..DOCK_NEW]), (s(&["programs", "settings", "phai-files", "b"]), &s(&["a", "c", "d", "e", "f"])[..]));
        let (p, k) = dropped(&p, &k, "b", false, kept_place(5));
        assert_eq!((p, &k[..DOCK_NEW]), (s(&["programs", "settings", "phai-files"]), &s(&["a", "c", "d", "e", "b"])[..]));
        assert_eq!(k.len(), 7, "those not shown are remembered, or they would come back as new ones");
        // full: no more than MAX_PINS main programs
        let many: Vec<String> = (0..MAX_PINS).map(|i| format!("p{i}")).collect();
        assert_eq!(dropped(&many, &[], "a", true, 3).0.len(), MAX_PINS);
        // after a restart: desktop.conf gives back the same
        let mut st = Settings::default();
        st.dock = Some(s(&["programs", "settings", "b"]));
        st.installed = s(&["c", "a", "phai-win run x=y,z.app"]);
        let back = Settings::parse(&st.to_text());
        assert_eq!((back.dock, back.installed), (st.dock.clone(), st.installed.clone()));
        let lines: String = (0..10_000).map(|i| format!("installed = p{i}\n")).collect();
        assert_eq!(Settings::parse(&lines).installed.len(), MAX_KEPT);
    }
}
