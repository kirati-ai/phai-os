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

use crate::canvas::{over, rgba, Canvas, Rect};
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

/// How much larger words are than Phai's own size.
pub fn text_k() -> f32 {
    text_px() as f32 / TEXT_DEFAULT as f32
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

/// The menu bar's words' baseline and its 16-pixel icons' top.
fn mb_base() -> i32 {
    menubar_h() * 2 / 3
}

fn mb_icon_y() -> i32 {
    (menubar_h() - 16) / 2
}
pub const FRAME_R: f32 = 10.0;
pub const DOCK_H: i32 = 58;
pub const DOCK_GAP: i32 = 8;
const TILE: i32 = 44;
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

/// The dock shows the first ones, the programs people use every day; the menu finds them all.
pub const DOCK_APPS: usize = 9;

/// Phai Server's own desktop (blueprint 7.1 decision 42): set once at start from /etc/phai-release.
static SERVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where a maximized window's content goes on a `w` x `h` screen: the whole width, from under the
/// menu bar and its own title bar down to the top of the dock (the owner, 2026-12-06: a maximized
/// window "ไม่เต็มหน้าจอ", then "ด้านล่างมันต้องถึงแค่ ด้านบน ของ กลุ่ม icon").
pub fn maximized(w: i32, h: i32) -> Rect {
    let top = menubar_h() + title_h();
    Rect::new(0, top, w, h - DOCK_GAP - DOCK_H - top)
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

/// Phai Server's programs: a server's tools, not a person's (the owner, 2026-12-03: "ชุดโปรแกรม
/// ติดตั้ง จะไม่เหมือนกัน เพราะ ต่างใช้คนละหน้าที่").
pub const SERVER_APPS: [App; 9] = [
    App { th: "ไผ่", en: "Programs", cmd: "programs", icon: "help" },
    App { th: "แผงควบคุม", en: "Control panel", cmd: "settings", icon: "settings" },
    App { th: "จัดการเซิร์ฟเวอร์", en: "Server manager", cmd: "server-manager", icon: "server" },
    // as Windows Server has File Explorer and Notepad: the machine's files, shares, logs and its
    // settings' files (the owner, 2026-12-07: "Do this list")
    App { th: "ไฟล์", en: "Files", cmd: "phai-files", icon: "files" },
    App { th: "สมุดจด", en: "Notes", cmd: "phai-notes", icon: "text" },
    App { th: "ไผ่มีอะไรให้", en: "About Phai", cmd: "about", icon: "help" },
    App { th: "เทอร์มินัลผู้ดูแล", en: "Admin terminal", cmd: "admin-terminal", icon: "terminal" },
    App { th: "ล็อกหน้าจอ", en: "Lock screen (Win+L)", cmd: "lock", icon: "key" },
    App { th: "ติดตั้งลงเครื่อง", en: "Install", cmd: "setup", icon: "install" },
];

/// The programs of this edition, the dock's first ones first.
pub fn apps() -> &'static [App] {
    apps_for(server())
}

/// The programs of the Server (true) or the Desktop.
pub fn apps_for(server: bool) -> &'static [App] {
    if server {
        &SERVER_APPS
    } else {
        with_windows_apps()
    }
}

/// The Desktop's programs and, after them, the Windows programs the person installed with
/// `phai-win` (crates/phai-win: one `ID.app` file each, `name=`/`box=`/`exe=`/`icon=` lines, in
/// ~/.local/share/phai-win/apps). Read again when that folder changes, looked at once a second.
fn with_windows_apps() -> &'static [App] {
    use std::sync::Mutex;
    use std::time::{Instant, SystemTime};
    struct Seen {
        looked: Option<Instant>,
        changed: (Option<SystemTime>, Option<SystemTime>),
        list: &'static [App],
    }
    static SEEN: Mutex<Seen> = Mutex::new(Seen { looked: None, changed: (None, None), list: &APPS });
    let Ok(mut seen) = SEEN.lock() else { return &APPS };
    if seen.looked.is_some_and(|t| t.elapsed().as_secs() < 1) {
        return seen.list;
    }
    seen.looked = Some(Instant::now());
    let Some(dir) = windows_apps_dir() else { return seen.list };
    let names_file = names_file();
    let changed = (std::fs::metadata(&dir).and_then(|m| m.modified()).ok(), names_file.as_ref().and_then(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()));
    if changed == seen.changed {
        return seen.list;
    }
    seen.changed = changed;
    let mut found: Vec<(String, String, Option<String>)> = std::fs::read_dir(&dir)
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
    let mut list: Vec<App> = APPS.iter().map(|a| App { th: a.th, en: a.en, cmd: a.cmd, icon: a.icon }).collect();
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
    // the names the person gave programs (แผงควบคุม > โปรแกรม > เปลี่ยนชื่อ)
    let given = names_file.and_then(|f| std::fs::read_to_string(f).ok()).map(|t| parse_names(&t)).unwrap_or_default();
    for a in list.iter_mut() {
        if let Some((_, n)) = given.iter().find(|(c, _)| c == a.cmd) {
            a.th = Box::leak(n.clone().into_boxed_str());
        }
    }
    seen.list = Box::leak(list.into_boxed_slice());
    seen.list
}

/// The names a person gave programs: `command = name` lines (a later line for the same command wins).
pub fn parse_names(text: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for l in text.lines() {
        let Some((c, n)) = l.split_once(" = ") else { continue };
        let (c, n) = (c.trim().to_string(), n.trim().to_string());
        if c.is_empty() || c.starts_with('#') {
            continue;
        }
        v.retain(|(x, _)| *x != c);
        if !n.is_empty() {
            v.push((c, n));
        }
    }
    v
}

/// ~/.config/phai/names of the person named in /etc/phai/desktop-user: the programs' names they chose.
pub fn names_file() -> Option<std::path::PathBuf> {
    let name = std::fs::read_to_string(crate::account::DESKTOP_USER).ok()?;
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let a = crate::account::find(&passwd, &group, name.trim())?;
    Some(std::path::Path::new(&a.home).join(".config/phai/names"))
}

/// ~/.local/share/phai-win/apps of the person named in /etc/phai/desktop-user.
fn windows_apps_dir() -> Option<std::path::PathBuf> {
    let name = std::fs::read_to_string(crate::account::DESKTOP_USER).ok()?;
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let a = crate::account::find(&passwd, &group, name.trim())?;
    Some(std::path::Path::new(&a.home).join(".local/share/phai-win/apps"))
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
    // ไผ่, แผงควบคุม, จัดการเซิร์ฟเวอร์, ไฟล์ on a Server (as Windows Server pins Server Manager and Explorer)
    pins_among(apps(), pins.as_deref(), if server() { 4 } else { DOCK_APPS })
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
                if let Some(i) = list.iter().position(|a| a.cmd == c.as_str()) {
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

/// Which pinned tile's place `x` is nearest, for a tile dragged along the dock (1 at least: ไผ่'s
/// place is its own); None with no tile but ไผ่.
pub fn dock_slot(d: &Dock, x: i32) -> Option<usize> {
    (1..d.apps.len()).min_by_key(|&k| (d.apps[k].x + d.apps[k].w / 2 - x).abs())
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
pub const APPS: [App; 22] = [
    App { th: "ไผ่", en: "Programs", cmd: "programs", icon: "help" },
    App { th: "แผงควบคุม", en: "Control panel", cmd: "settings", icon: "settings" },
    // ไฟล์ is Phai's own since 2026-12-07 (phai-files, made through Studio), in Thunar's place
    App { th: "ไฟล์", en: "Files", cmd: "phai-files", icon: "files" },
    App { th: "หนังและเพลง", en: "mpv", cmd: "mpv --player-operation-mode=pseudo-gui", icon: "media" },
    App { th: "ดูรูป", en: "Pictures", cmd: "phai-view", icon: "photos" },
    App { th: "แอป Windows", en: "Wine", cmd: "wine winefile", icon: "window" },
    App { th: "เครื่องคิดเลข", en: "Calculator", cmd: "phai-calc", icon: "calc" },
    App { th: "สมุดจด", en: "Notes", cmd: "phai-notes", icon: "text" },
    App { th: "เทอร์มินัล", en: "Terminal", cmd: "foot", icon: "terminal" },
    // past the dock's first nine: its icon is the bamboo, as ไผ่'s (the programs) is, and the dock
    // showed two bamboos (the owner, 2026-12-06: "ทำไมมี phai icon ขึ้น 2 ที่?")
    App { th: "ไผ่มีอะไรให้", en: "About Phai", cmd: "about", icon: "help" },
    App { th: "เทอร์มินัลผู้ดูแล", en: "Admin terminal", cmd: "admin-terminal", icon: "terminal" },
    App { th: "ล็อกหน้าจอ", en: "Lock screen (Win+L)", cmd: "lock", icon: "key" },
    App { th: "ติดตั้งลงเครื่อง", en: "Install", cmd: "setup", icon: "install" },
    App { th: "ดอกไม้", en: "Flower", cmd: "weston-flower", icon: "add" },
    App { th: "ควันเขียว", en: "Smoke", cmd: "weston-smoke", icon: "network" },
    App { th: "ภาพทดสอบ", en: "Simple SHM", cmd: "weston-simple-shm", icon: "office" },
    App { th: "จุดคลิก", en: "Click dot", cmd: "weston-clickdot", icon: "edit" },
    App { th: "จับภาพจอ", en: "Screenshot (Print Screen)", cmd: "screenshot", icon: "photos" },
    App { th: "คู่มือ", en: "Guide", cmd: "phai-help", icon: "help" },
    App { th: "ศูนย์โปรแกรม", en: "Programs and updates", cmd: "phai-center", icon: "install" },
    // last, so no program's place in the list moves
    App { th: "ออกจากระบบ", en: "Log out", cmd: "logout", icon: "user" },
    App { th: "ผู้ใช้", en: "Users", cmd: "users", icon: "user" },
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

/// Words in an app id (xdg_toplevel.set_app_id) that say which of APPS a window belongs to: the
/// ids seen on the VM (phai-calc, phai-notes, phai-files, firefox, winefile.exe...).
const OWNERS: [(&str, &str); 10] = [
    ("phai-files", "phai-files"),
    ("mpv", "mpv --player-operation-mode=pseudo-gui"),
    ("phai-view", "phai-view"),
    ("phai-help", "phai-help"),
    ("phai-center", "phai-center"),
    (".exe", "wine winefile"),
    ("wine", "wine winefile"),
    ("phai-calc", "phai-calc"),
    ("phai-notes", "phai-notes"),
    ("foot", "foot"),
];

pub fn owner(app_id: &str, title: &str) -> Owner {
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

/// The dock's tiles after the everyday programs: every other program with windows open, once
/// each, in the order given (the order they were opened).
pub fn extras(owners: &[Owner]) -> Vec<Owner> {
    let mut v: Vec<Owner> = Vec::new();
    let pins = pinned();
    for o in owners {
        if matches!(o, Owner::App(i) if pins.contains(i)) || v.contains(o) {
            continue;
        }
        v.push(o.clone());
    }
    v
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
    /// The showcase (ไผ่มีอะไรให้) or the settings, built-in windows.
    pub showcase: bool,
    pub settings: Option<&'a Settings>,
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
    Grip,
    Content,
}

/// Windows fading in or out where they stand, or pouring to or from their dock tile (the genie,
/// when chosen in ตั้งค่า): see Scene::ghosts. phai-display also draws them by themselves, over a
/// picture of the screen kept from before, so a fading window costs only its own pixels.
#[allow(clippy::type_complexity)]
pub fn draw_ghosts(c: &mut Canvas, ghosts: &[(&[u32], usize, usize, Rect, Option<Rect>, f32)]) {
    for &(px, pw, ph, from, to, t) in ghosts {
        match to {
            Some(tile) => c.genie(px, pw, ph, from, tile, t),
            None => {
                let a = fading(t);
                if a > 0.15 {
                    c.shadow(from, FRAME_R, 18.0, 6, 0.4 * a);
                }
                c.picture_scaled(px, pw, ph, from, a);
            }
        }
    }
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
fn button(content: Rect, k: i32) -> Rect {
    Rect::new(content.right() - 24 - k * 20, content.y - title_h() + 8, 12, 12)
}

const LIGHTS: [Part; 3] = [Part::Close, Part::Maximize, Part::Minimize];

/// What a window takes on the screen: its frame, or only its content when the program draws its
/// own frame.
pub fn outline(content: Rect, framed: bool) -> Rect {
    if framed { frame(content) } else { content }
}

/// The part of a window at (x, y), framed by Phai or not.
pub fn part_of(content: Rect, framed: bool, x: i32, y: i32) -> Option<Part> {
    if framed {
        return part(content, x, y);
    }
    if !content.contains(x, y) {
        return None;
    }
    if Rect::new(content.right() - 14, content.bottom() - 14, 16, 16).contains(x, y) {
        return Some(Part::Grip);
    }
    Some(Part::Content)
}

/// The part of a window frame at (x, y).
pub fn part(content: Rect, x: i32, y: i32) -> Option<Part> {
    let f = frame(content);
    if !f.grow(2).contains(x, y) {
        return None;
    }
    if Rect::new(f.right() - 14, f.bottom() - 14, 16, 16).contains(x, y) {
        return Some(Part::Grip);
    }
    for k in 0..3 {
        if button(content, k).grow(3).contains(x, y) {
            return Some(LIGHTS[k as usize]);
        }
    }
    if y < content.y {
        Some(Part::Title)
    } else {
        Some(Part::Content)
    }
}

/// The menu bar's places.
pub struct MenuBar {
    pub bar: Rect,
    pub start: Rect,
    pub lang: Rect,
    /// The sound: a click mutes, the wheel over it changes the volume.
    pub sound: Rect,
    pub battery: Rect,
    /// Take the plugged-in drives off safely.
    pub drive: Rect,
}

pub fn menubar(w: i32) -> MenuBar {
    // every place grown with the text size (tx), from the right: the clock, the language, the sound,
    // the battery, the drives
    let h = menubar_h();
    MenuBar { bar: Rect::new(0, 0, w, h), start: Rect::new(6, 2, tx(58), h - 4), lang: Rect::new(w - tx(196), 4, tx(40), h - 8), sound: Rect::new(w - tx(262), 4, tx(60), h - 8), battery: Rect::new(w - tx(362), 4, tx(96), h - 8), drive: Rect::new(w - tx(394), 4, tx(28), h - 8) }
}

/// The dock's places: the programs, then the open windows.
pub struct Dock {
    pub dock: Rect,
    pub apps: Vec<Rect>,
    pub wins: Vec<Rect>,
}

pub fn dock(w: i32, h: i32, apps: usize, wins: usize) -> Dock {
    let gap = 6;
    // never wider than the screen: what does not fit is in the menu (and its windows still open)
    let fit = ((w - 40 - 16 - 14 + gap) / (TILE + gap)).max(1) as usize;
    // more pinned than fit (a narrow screen): the first that fit, the rest in the program panel
    let apps = apps.min(fit);
    let wins = wins.min(fit - apps);
    let sep = if wins > 0 { 14 } else { 0 };
    let n = (apps + wins) as i32;
    let total = 16 + n * TILE + (n - 1).max(0) * gap + sep;
    let dock = Rect::new((w - total) / 2, h - DOCK_GAP - DOCK_H, total, DOCK_H);
    let y = dock.y + (DOCK_H - TILE) / 2;
    let apps_r = (0..apps as i32).map(|i| Rect::new(dock.x + 8 + i * (TILE + gap), y, TILE, TILE)).collect();
    let after = dock.x + 8 + apps as i32 * (TILE + gap) + sep;
    let wins_r = (0..wins as i32).map(|i| Rect::new(after + i * (TILE + gap), y, TILE, TILE)).collect();
    Dock { dock, apps: apps_r, wins: wins_r }
}

/// The program panel, as Windows 11's Start (the owner, 2026-12-05: "ต้องมี program panel ที่รวมทุก
/// program", "ไม่ต้องเอาไว้ด้านข้างๆ และทำเมนู เยอะแยะ แบบนั้น จนล้นหน้าจอ", and Windows' Start as
/// the example): in the middle of the screen, search on top; ปักหมุด (the dock's programs) as a grid
/// and ทั้งหมด as category cards (four icons each; a click shows its programs); what was searched
/// for as a grid; the body scrolls; the person, lock, log out and power along the bottom.
pub struct Menu {
    pub panel: Rect,
    pub search: Rect,
    /// Where the body scrolls (items outside it are not drawn or hit).
    pub body: Rect,
    /// Every place to click, in screen coordinates with the scroll applied.
    pub items: Vec<(Rect, MenuItem)>,
    /// Section names and where they are drawn.
    pub heads: Vec<(Rect, String)>,
    /// How tall the body's content is (to stop the scroll at its end).
    pub content_h: i32,
    pub person: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MenuItem {
    App(usize),
    Category(usize),
    /// Back from a category to ทั้งหมด.
    Back,
    Lock,
    Logout,
    Power,
}

/// The categories of ทั้งหมด.
pub const CATEGORIES: [&str; 6] = ["อินเทอร์เน็ต", "งานเอกสาร", "รูป เพลง และวิดีโอ", "เครื่องมือ", "โปรแกรม Windows", "ทดลอง"];

/// A program's category (by its command).
pub fn category(cmd: &str) -> usize {
    let c = cmd.split_whitespace().next().unwrap_or("");
    match c {
        // อินเทอร์เน็ต (0) waits for Phai's own web and mail
        "phai-notes" => 1,
        "mpv" | "phai-view" | "screenshot" => 2,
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
    (0..apps().len()).filter(|&i| !matches!(apps()[i].cmd, "lock" | "logout" | "programs") && (apps()[i].cmd != "setup" || live)).collect()
}

/// A cell of the program panel.
pub const CELL: (i32, i32) = (88, 76);

/// The panel on a `w` x `h` screen: `query` typed, the body scrolled by `scroll` pixels, a
/// category open or not.
pub fn menu(query: &str, scroll: i32, cat: Option<usize>, w: i32, h: i32) -> Menu {
    // a cell: the icon (32) and its name under it, the name's room grown with the text size
    let (cw, ch) = (tx(CELL.0), CELL.1 - 18 + tx(18));
    let cols = ((w - 80 - 40) / cw).clamp(1, 6);
    let pw = cols * cw + 40;
    // small and plain (the owner, 2026-12-05: "ทำอะไรให้เล็กๆ ดูมินิมอล หน่อย อย่าใหญ่เบ้อเร่อ")
    // resting on the dock's top edge, no gap, as the Phai menu hangs from the menu bar (the owner,
    // 2026-12-06: "เมนู กดที่ ไผ่ logo ให้ชิดติดกับ ขอบของ กลุ่ม icon ด้านล่าง")
    let dock_top = h - DOCK_GAP - DOCK_H;
    let ph = (dock_top - menubar_h() - 12).min(540);
    let panel = Rect::new((w - pw) / 2, dock_top - ph, pw, ph);
    let search = Rect::new(panel.x + 20, panel.y + 14, pw - 40, tx(28));
    let top = 24 + tx(28);
    let bar_h = tx(30);
    let body = Rect::new(panel.x + 8, panel.y + top, pw - 16, ph - top - bar_h - 22);
    let mut items = Vec::new();
    let mut heads = Vec::new();
    let x0 = panel.x + 20;
    let mut y = body.y + 6 - scroll;
    let grid = |items: &mut Vec<(Rect, MenuItem)>, y: &mut i32, list: &[usize]| {
        for (k, &i) in list.iter().enumerate() {
            let k = k as i32;
            items.push((Rect::new(x0 + (k % cols) * cw, *y + (k / cols) * ch, cw - 4, ch - 4), MenuItem::App(i)));
        }
        *y += (list.len() as i32 + cols - 1) / cols * ch;
    };
    let found = find(query);
    let all = listed();
    if !query.trim().is_empty() {
        let list: Vec<usize> = found.into_iter().filter(|i| all.contains(i)).collect();
        grid(&mut items, &mut y, &list);
    } else if let Some(c) = cat {
        heads.push((Rect::new(x0 + 40, y, pw - 80, 30), CATEGORIES[c.min(CATEGORIES.len() - 1)].to_string()));
        items.push((Rect::new(x0, y, 34, 30), MenuItem::Back));
        y += 40;
        let list: Vec<usize> = all.iter().copied().filter(|&i| category(apps()[i].cmd) == c).collect();
        grid(&mut items, &mut y, &list);
    } else {
        heads.push((Rect::new(x0 + 6, y, 200, tx(22)), "ปักหมุด".into()));
        y += tx(26);
        let mut pinned: Vec<usize> = pinned().into_iter().filter(|i| all.contains(i)).collect();
        // trying Phai from the CD: the installer first
        if let Some(s) = app_index("setup").filter(|s| live() && !pinned.contains(s)) {
            pinned.insert(0, s);
        }
        grid(&mut items, &mut y, &pinned);
        heads.push((Rect::new(x0 + 6, y + 4, 200, tx(22)), "ทั้งหมด".into()));
        y += tx(30);
        let used: Vec<usize> = (0..CATEGORIES.len()).filter(|&c| all.iter().any(|&i| category(apps()[i].cmd) == c)).collect();
        let per = 3;
        let card_w = (pw - 40 - (per - 1) * 12) / per;
        // a card: four icons in two rows, its name under them
        let card_h = 80 + tx(20);
        for (k, &c) in used.iter().enumerate() {
            let k = k as i32;
            items.push((Rect::new(x0 + (k % per) * (card_w + 12), y + (k / per) * (card_h + 4), card_w, card_h), MenuItem::Category(c)));
        }
        y += (used.len() as i32 + per - 1) / per * (card_h + 4);
    }
    let content_h = y + scroll - body.y + 8;
    let mut items: Vec<(Rect, MenuItem)> = items.into_iter().filter(|(r, it)| matches!(it, MenuItem::Back) || (r.bottom() > body.y && r.y < body.bottom())).collect();
    let bar_y = panel.bottom() - bar_h - 10;
    let person = Rect::new(panel.x + 20, bar_y, tx(240), bar_h);
    items.push((Rect::new(panel.right() - 20 - 3 * 36, bar_y, 32, bar_h), MenuItem::Lock));
    items.push((Rect::new(panel.right() - 20 - 2 * 36, bar_y, 32, bar_h), MenuItem::Logout));
    items.push((Rect::new(panel.right() - 20 - 36, bar_y, 32, bar_h), MenuItem::Power));
    Menu { panel, search, body, items, heads, content_h, person }
}

/// The programs shown, in order (what the keys move through and Enter opens).
pub fn menu_apps(m: &Menu) -> Vec<usize> {
    m.items.iter().filter_map(|(_, it)| if let MenuItem::App(i) = it { Some(*i) } else { None }).collect()
}

/// Thai date and time (Thailand, UTC+7; the Buddhist year).
pub struct When {
    pub hour: u32,
    pub minute: u32,
    pub weekday: usize,
    pub day: u32,
    pub month: usize,
    pub year_be: i64,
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

/// A request from a program of the session (phai-app's `ask_owner`, the `phai-ask` socket): what
/// to run as root after the owner's password. Only these; anything else is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnerAsk {
    /// ไฟล์ at a folder, as the machine's keeper.
    Files(String),
    /// สมุดจด at a file, with a draft of what was typed (a file the person owns), if any.
    Notes(String, Option<String>),
    /// A folder shared (or no longer) by the Server's file sharing.
    Share(String),
    Unshare(String),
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
            _ => return None,
        })
    }

    /// What the owner's window says, and what runs as root.
    pub fn plan(&self) -> (String, Vec<String>) {
        let name = |p: &str| p.rsplit('/').find(|s| !s.is_empty()).unwrap_or(p).to_string();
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
        }
    }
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
    let w = When::from_unix(unix);
    format!("{} {} {}", w.day, MONTHS_SHORT[w.month], w.year_be)
}

/// The second line of a program on แผงควบคุม's programs page, as Windows' Installed apps has
/// it: the version, who makes it, the day and the size, whichever are known.
pub fn program_line(kind: &str, version: &str, maker: &str, day: Option<i64>, size: Option<u64>) -> String {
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
    if let Some(n) = size.filter(|&n| n > 0) {
        v.push(size_words(n));
    }
    if !kind.is_empty() {
        v.insert(0, kind.to_string());
    }
    v.join(" · ")
}

/// A screenshot's file name: ภาพหน้าจอ and the time, in the Thai year (Buddhist Era).
pub fn shot_name(unix: i64) -> String {
    let w = When::from_unix(unix);
    format!("ภาพหน้าจอ {}-{:02}-{:02} {:02}.{:02}.{:02}.png", w.year_be, w.month + 1, w.day, w.hour, w.minute, unix.rem_euclid(60))
}

pub const DAYS: [&str; 7] = ["อาทิตย์", "จันทร์", "อังคาร", "พุธ", "พฤหัสบดี", "ศุกร์", "เสาร์"];
pub const DAYS_SHORT: [&str; 7] = ["อา.", "จ.", "อ.", "พ.", "พฤ.", "ศ.", "ส."];
pub const MONTHS: [&str; 12] = ["มกราคม", "กุมภาพันธ์", "มีนาคม", "เมษายน", "พฤษภาคม", "มิถุนายน", "กรกฎาคม", "สิงหาคม", "กันยายน", "ตุลาคม", "พฤศจิกายน", "ธันวาคม"];
pub const MONTHS_SHORT: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];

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

impl When {
    /// From seconds since 1970 (UTC), in the machine's time zone (the one chosen when
    /// installing; Thailand's when none can be read).
    pub fn from_unix(secs: i64) -> When {
        let t = secs + zone_offset(secs) as i64;
        let days = t.div_euclid(86400);
        let sod = t.rem_euclid(86400);
        // civil from days (H. Hinnant's algorithm)
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
        When { hour: (sod / 3600) as u32, minute: (sod / 60 % 60) as u32, weekday: (days + 4).rem_euclid(7) as usize, day: d as u32, month: (m - 1) as usize, year_be: y + 543 }
    }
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
}

/// The face a document's run is drawn in: the file found for its family, bold and italic, and
/// what is made up because the family lacks it (a family with no italic face is leaned, one with
/// no bold face made heavier, as Word does), with its glyphs.
pub struct RunFont {
    font: Font,
    cache: Cache,
    fake_bold: bool,
    fake_italic: bool,
}

impl Faces {
    pub const MAX_FONTS: usize = 48;
    pub const MAX_BYTES: usize = 256 << 20;
    pub const MAX_FILE: u64 = 64 << 20;

    /// The face named `name` read (once), from the installed ones: true when there is one.
    fn load(&mut self, name: &str) -> bool {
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
            .and_then(|f| std::fs::read(&f.path).ok().and_then(|d| Font::parse_index(d, f.index).ok()));
        self.bytes += font.as_ref().map_or(0, |f| f.data().len());
        let found = font.is_some();
        self.fonts.insert(key, font.map(|f| (f, Cache::default())));
        found
    }

    /// The list of installed fonts given rather than read from the machine (tests, a Desktop
    /// that knows its own fonts).
    pub fn with_list(list: Vec<phai_font::system::FontName>) -> Faces {
        Faces { list: Some(list), ..Default::default() }
    }

    /// The list of installed faces given rather than read from the machine (tests, a Desktop that
    /// knows its own fonts).
    pub fn with_faces(faces: Vec<phai_font::system::FaceName>) -> Faces {
        Faces { face_list: Some(faces), ..Default::default() }
    }

    /// The face of family `name` nearest to `bold` and `italic` read (once): true when the family
    /// is installed. Bounded as [`Faces::load`] is.
    fn load_run(&mut self, name: &str, bold: bool, italic: bool) -> bool {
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
        let found = phai_font::system::find_face(list, name, bold, italic)
            .filter(|f| std::fs::metadata(&f.path).is_ok_and(|m| m.len() <= Faces::MAX_FILE))
            .and_then(|f| std::fs::read(&f.path).ok().and_then(|d| Font::parse_index(d, f.index).ok()).map(|font| (font, f.weight, f.italic)));
        let run = found.map(|(font, weight, slanted)| RunFont { font, cache: Cache::default(), fake_bold: bold && weight < 600, fake_italic: italic && !slanted });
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
        Look { regular: again(&self.regular), bold: again(&self.bold), cache: Default::default(), cache_bold: Default::default(), icons: self.icons.clone(), wallpaper: self.wallpaper.clone(), frosted: self.frosted.clone(), apps: self.apps.clone(), layouts: Default::default(), words: None, scale: self.scale, faces: Default::default() }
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
    std::thread::scope(|scope| {
        for ((wl, wc), band) in workers.iter_mut().zip(parts.iter().skip(1)) {
            if (wc.w, wc.h, wc.scale) != (c.w, c.h, c.scale) {
                *wc = Canvas::scaled(c.w, c.h, c.scale);
            }
            wc.clip = *band;
            // a new screen size made a new wallpaper
            if !std::sync::Arc::ptr_eq(&wl.wallpaper, &look.wallpaper) {
                (wl.wallpaper, wl.frosted) = (look.wallpaper.clone(), look.frosted.clone());
            }
            scope.spawn(move || draw(wc, wl, s));
        }
        c.clip = parts[0];
        draw(c, look, s);
    });
    c.clip = clip;
    for ((_, wc), band) in workers.iter().zip(parts.iter().skip(1)) {
        let b = c.visible(*band);
        for y in b.y..b.bottom() {
            let a = y as usize * c.w + b.x as usize;
            c.px[a..a + b.w as usize].copy_from_slice(&wc.px[a..a + b.w as usize]);
        }
    }
}

/// Everything there is to draw now.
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

/// The open windows as tabs on the menu bar, in the order they were opened (the owner,
/// 2026-12-05: "โปรแกรมก้ไปซ้อนๆ กันที่ taskbar ด้านบน ให้คลิกเลือกได้"): between ไผ่ and the
/// drive's button, each as wide as the room allows between 72 and 136 pixels. What does not fit
/// has no tab (its window is still in the dock).
pub fn tabs(w: i32, n: usize) -> Vec<Rect> {
    let mb = menubar(w);
    let (left, right) = (mb.start.right() + 10, mb.drive.x - 12);
    let gap = 4;
    let room = right - left;
    if n == 0 || room < TAB_MIN {
        return vec![];
    }
    let fit = ((room + gap) / (TAB_MIN + gap)) as usize;
    let n = n.min(fit);
    let tw = ((room + gap) / n as i32 - gap).clamp(TAB_MIN, TAB_MAX);
    (0..n as i32).map(|k| Rect::new(left + k * (tw + gap), 3, tw, menubar_h() - 6)).collect()
}

const TAB_MIN: i32 = 72;
const TAB_MAX: i32 = 136;

pub struct Scene<'a> {
    /// The pointer's picture (Phai's cursor set, or a program's own); None: the drawn arrow.
    pub cursor: Option<&'a crate::cursor::Cursor>,
    pub windows: Vec<WinView<'a>>,
    /// The open windows for the dock, in the order they were opened.
    pub tasks: Vec<Task<'a>>,
    /// The name of the program in front, for the menu bar.
    pub app: &'a str,
    /// Running from the CD (the installer's icon shows).
    pub live: bool,
    /// The desktop icons' size in pixels.
    pub icon_px: i32,
    /// The water-drop springs: how far each thing under the pointer has swelled.
    pub springs: Option<&'a crate::spring::Springs>,
    pub menu: Option<(&'a str, usize)>,
    /// The right-click menu: its rows (words, icon, can be chosen) and where it was opened.
    pub ctx: Option<(&'a [(String, &'static str, bool)], (i32, i32))>,
    /// The program panel's scroll (pixels) and the category open.
    pub menu_scroll: i32,
    pub menu_cat: Option<usize>,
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
    /// Windows fading in or out where they stand, or with the genie chosen, pouring to or from
    /// their dock tile: the picture, its size, the window's place, the tile (None: fading), the
    /// step from 0 (the window) to 1 (gone).
    pub ghosts: Vec<(&'a [u32], usize, usize, Rect, Option<Rect>, f32)>,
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
    /// Alt+Tab: each window's picture (pixels, width, height; empty: none), title and icon, and
    /// the one chosen.
    pub switcher: Option<(&'a [(&'a [u32], usize, usize, &'a str, &'a str)], usize)>,
    /// Snap: where a window dragged to an edge would go; the green light's menu of a window (its
    /// content).
    pub snap_target: Option<Zone>,
    pub snap_menu: Option<Rect>,
    /// The Phai menu open: the person's name and the programs opened lately (newest first).
    pub phai_menu: Option<(&'a str, &'a [&'a str])>,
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
    /// While a new password is set: the one that signed in, and the new one typed first.
    pub old: String,
    pub first: String,
    /// The Server is being asked: Enter waits, the note says so.
    pub busy: bool,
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
}

/// The login page's entry for "someone of the office" (no login name of its own).
pub const OTHER: &str = "";
pub const OTHER_SHOWN: &str = "คนอื่นในออฟฟิศ";

impl Login {
    /// The login page for these people, the one named `first` chosen (the last to log in).
    pub fn of(people: Vec<(String, String)>, first: &str) -> Login {
        let chosen = people.iter().position(|(n, _)| n == first).unwrap_or(0);
        let who = people.get(chosen).map(|p| p.1.clone()).unwrap_or_default();
        Login { who, people, chosen, ..Default::default() }
    }

    /// The page of a machine in `server`'s office: [`OTHER`] last; chosen if no one else is there.
    pub fn with_office(mut self, server: &str) -> Login {
        self.office = Some(server.to_string());
        self.people.retain(|p| p.0 != OTHER);
        self.people.push((OTHER.into(), OTHER_SHOWN.into()));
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
        } else {
            let stops = phai_font::shape::caret_stops(&self.password);
            let cut = stops.iter().rev().nth(1).copied().unwrap_or(0);
            self.password.truncate(cut);
        }
    }

    /// Enter on the name: the password next. False when there is no name yet.
    pub fn name_done(&mut self) -> bool {
        if self.typed.is_empty() {
            self.note = "พิมพ์ชื่อเข้าระบบของออฟฟิศก่อน".into();
            return false;
        }
        self.step = Step::Password;
        self.who = self.typed.clone();
        self.note.clear();
        true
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
            Step::Name => format!("พิมพ์ชื่อเข้าระบบของออฟฟิศ {office}"),
            Step::New => "บัญชีนี้ต้องตั้งรหัสผ่านใหม่ก่อนใช้ (อย่างน้อย 8 ตัว)".into(),
            Step::Again => "พิมพ์รหัสผ่านใหม่อีกครั้ง".into(),
            Step::Password if self.locked => "ล็อกอยู่ ใส่รหัสผ่านเพื่อกลับไปทำงานต่อ".into(),
            Step::Password => "ใส่รหัสผ่านเพื่อเข้าใช้".into(),
        }
    }

    /// Whether the page shows the people to choose from (not on the lock screen: the one who
    /// locked it comes back).
    pub fn choosing(&self) -> bool {
        self.people.len() > 1 && !self.locked
    }
}

/// Where each person is on the login page: a row under the card, in the middle.
pub fn login_people(w: i32, h: i32, n: usize) -> Vec<Rect> {
    let (card, _) = login_card(w, h);
    let (pw, gap) = (112, 12);
    let n = n.min(((w - 40) / (pw + gap)).max(1) as usize) as i32;
    let x0 = (w - (n * pw + (n - 1) * gap)) / 2;
    (0..n).map(|i| Rect::new(x0 + i * (pw + gap), card.bottom() + 22, pw, 104)).collect()
}



/// The eye at the right of a password field (the owner, 2026-12-05: "ช่อง password ให้มีลูกตาเปิดดูได้
/// ด้วย เผื่อคนคีย์กดแป้นผิด"): pressed, what is typed shows; pressed again, dots.
pub fn eye_rect(field: Rect) -> Rect {
    Rect::new(field.right() - 36, field.y + (field.h - 24) / 2, 28, 24)
}

fn draw_eye(c: &mut Canvas, look: &Look, field: Rect, shown: bool) {
    let e = eye_rect(field);
    icon(c, look, if shown { "eye-off-16" } else { "eye-16" }, e.x + 6, e.y + 4, (170, 215, 190));
}

/// A password in `field`: dots, one a letter, or the letters when `shown`; then the caret, the eye.
fn draw_secret(c: &mut Canvas, look: &mut Look, field: Rect, value: &str, shown: bool, caret: bool, left: i32) {
    let room = field.w - (left - field.x) - 44;
    let end = if shown {
        let t = fit(look, value, 15.0, false, room as f32);
        left + text(c, look, &t, 15.0, left, field.y + field.h / 2 + 6, TEXT, false) as i32
    } else {
        let n = (value.chars().count() as i32).min(room / 12);
        for k in 0..n {
            c.round(Rect::new(left + k * 12, field.y + (field.h - 8) / 2, 8, 8), 4.0, |_, _, _| rgba(232, 255, 243, 235));
        }
        left + n * 12
    };
    if caret {
        c.fill(Rect::new(end + 2, field.y + (field.h - 19) / 2, 2, 19), rgba(52, 211, 153, 255));
    }
    draw_eye(c, look, field, shown);
}

/// Where the login card is on a `w` x `h` screen, and its password field.
pub fn login_card(w: i32, h: i32) -> (Rect, Rect) {
    let card = Rect::new((w - 420) / 2, (h - 250) / 2 + 40, 420, 250);
    (card, Rect::new(card.x + 40, card.y + 132, card.w - 80, 36))
}

/// The language indicator at (x, y), 16 px: ก for Thai, A for English, underlined for Caps Lock.
fn lang_mark(c: &mut Canvas, look: &Look, x: i32, y: i32, thai: bool, caps: bool) {
    icon(c, look, if thai { "lang-th-16" } else { "lang-en-16" }, x, y, TEXT);
    if caps && !thai {
        c.fill(Rect::new(x + 4, y + 17, 8, 2), rgba(52, 211, 153, 255));
    }
}

fn draw_login(c: &mut Canvas, look: &mut Look, w: i32, h: i32, l: &Login, when: &When, thai: bool) {
    // the time large above, as a phone's lock screen
    let time = format!("{:02}:{:02}", when.hour, when.minute);
    let tw = look.width(&time, 64.0, true) as i32;
    text(c, look, &time, 64.0, (w - tw) / 2, h / 2 - 150, TEXT, true);
    let date = format!("วัน{} {} {} {}", DAYS[when.weekday], when.day, MONTHS[when.month], when.year_be);
    let dw = look.width(&date, 18.0, false) as i32;
    text(c, look, &date, 18.0, (w - dw) / 2, h / 2 - 115, DIM, false);
    let (card, field) = login_card(w, h);
    c.shadow(card, 18.0, 26.0, 10, 0.5);
    c.glass(card, 18.0, &look.frosted, 0.5, 0.25);
    icon(c, look, "user", card.x + (card.w - 24) / 2, card.y + 26, EMERALD);
    let nw = look.width(&l.who, 20.0, true) as i32;
    text(c, look, &l.who, 20.0, card.x + (card.w - nw) / 2, card.y + 80, TEXT, true);
    let hint = l.asks();
    let hw = look.width(&hint, 13.0, false) as i32;
    text(c, look, &hint, 13.0, card.x + (card.w - hw) / 2, card.y + 108, DIM, false);
    c.round(field, 10.0, |_, _, d| if d > -1.4 { rgba(52, 211, 153, 220) } else { rgba(0, 0, 0, 120) });
    if l.step == Step::Name {
        // a name is no secret: shown, no eye
        let f = Rect::new(field.x, field.y, field.w - 28, field.h);
        let t = fit(look, &l.typed, 15.0, false, (f.w - 44) as f32);
        let end = field.x + 14 + text(c, look, &t, 15.0, field.x + 14, f.y + f.h / 2 + 6, TEXT, false) as i32;
        c.fill(Rect::new(end + 2, f.y + (f.h - 19) / 2, 2, 19), rgba(52, 211, 153, 255));
    } else {
        draw_secret(c, look, Rect::new(field.x, field.y, field.w - 28, field.h), &l.password, l.show, !l.busy, field.x + 14);
    }
    // the language being typed, inside the field, left of the eye
    lang_mark(c, look, field.right() - 30, field.y + 10, thai, false);
    let hint = if l.choosing() { "กด Enter เพื่อเข้าใช้ · ลูกศรซ้ายขวาเลือกคน · ~ สลับไทย/อังกฤษ" } else { "กด Enter เพื่อเข้าใช้ · ~ สลับไทย/อังกฤษ" };
    let (note, col) = if l.note.is_empty() { (hint.to_string(), (110, 160, 135)) } else if l.busy { (l.note.clone(), (170, 230, 200)) } else { (l.note.clone(), (250, 170, 160)) };
    let ow = look.width(&note, 13.0, false) as i32;
    text(c, look, &note, 13.0, card.x + (card.w - ow) / 2, field.bottom() + 30, col, false);
    if !l.choosing() {
        return;
    }
    // everyone who can log in: a round picture, the name under it (not a first letter: Phai's Thai
    // face is loopless, and ร or น alone reads as a Latin s or u)
    for (i, r) in login_people(w, h, l.people.len()).into_iter().enumerate() {
        let on = i == l.chosen;
        if on {
            c.round(r, 16.0, |_, _, d| if d > -1.4 { rgba(52, 211, 153, 200) } else { rgba(52, 211, 153, 46) });
        }
        let disc = Rect::new(r.x + (r.w - 52) / 2, r.y + 10, 52, 52);
        c.round(disc, 26.0, |_, _, d| if d > -1.4 { rgba(150, 255, 200, 120) } else if on { rgba(16, 120, 80, 235) } else { rgba(10, 60, 40, 200) });
        icon(c, look, "user", disc.x + 14, disc.y + 14, if on { TEXT } else { (170, 230, 200) });
        let name = &l.people[i].1;
        let mut shown = name.clone();
        while look.width(&shown, 13.0, false) as i32 > r.w - 8 && shown.chars().count() > 2 {
            shown.pop();
        }
        if shown != *name {
            shown.push('…');
        }
        let nw = look.width(&shown, 13.0, on) as i32;
        text(c, look, &shown, 13.0, r.x + (r.w - nw) / 2, r.y + 88, if on { TEXT } else { DIM }, on);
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
            let (fb, fi) = (run.fake_bold, run.fake_italic);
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
            let (g, w) = layout(&fonts, s, px);
            self.faces.run_layouts.insert(key, (g.clone(), w));
            return (g, w, fb, fi);
        }
        let (g, w) = self.shaped(s, px, bold).clone();
        (g, w, false, italic)
    }

    /// A document's run as [`text_run`] draws it, for a program that draws it elsewhere (ใบไผ่'s
    /// PDF: the same glyphs embedded): its glyphs shaped at `px` (each glyph's `font` a place in the
    /// fonts given back), its width, whether bold and italic are made up, and the fonts (the face's,
    /// then the desktop's fallbacks it was shaped with). Control characters are left out and a tab
    /// is four spaces, as on the screen: `s` should have none for the clusters to be its offsets.
    #[allow(clippy::type_complexity)]
    pub fn run_glyphs(&mut self, face: Option<&str>, s: &str, px: f32, bold: bool, italic: bool) -> (Vec<Placed>, f32, bool, bool, Vec<&Font>) {
        let (glyphs, w, fake_bold, fake_italic) = self.shaped_run(face, s, px, bold, italic);
        let key = face.map(|n| (n.trim().to_lowercase(), bold, italic));
        let Look { regular, bold: heavy, faces, .. } = self;
        let fonts: Vec<&Font> = match key.and_then(|k| faces.runs.get(&k)) {
            Some(Some(run)) => std::iter::once(&run.font).chain(if bold { heavy.iter() } else { regular.iter() }).collect(),
            _ => if bold { heavy.iter().collect() } else { regular.iter().collect() },
        };
        (glyphs, w, fake_bold, fake_italic, fonts)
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
                Some(Some(run)) => run.font.line_metrics(),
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
            let RunFont { font, cache, .. } = run;
            // the fonts it was shaped with ([`Look::shaped_run`]): the bold ones after the face for bold
            let fallback = if bold { &*heavy } else { &*regular };
            let fonts: Vec<&Font> = std::iter::once(&*font).chain(fallback.iter()).collect();
            draw_glyphs_styled(c, &glyphs, &fonts, cache, px, x, y, color, fake_italic, fake_bold);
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

/// Text cut to fit `max` pixels, with an ellipsis.
fn fit(look: &mut Look, s: &str, size: f32, bold: bool, max: f32) -> String {
    if look.width(s, size, bold) <= max {
        return s.to_string();
    }
    let stops = phai_font::shape::caret_stops(s);
    for &end in stops.iter().rev() {
        let t = format!("{}…", &s[..end]);
        if look.width(&t, size, bold) <= max {
            return t;
        }
    }
    String::new()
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
        for (dx, dy) in [(-2, 0), (2, 0), (0, -2), (0, 2)] {
            let a: Vec<u8> = alpha.iter().map(|v| v / 3).collect();
            c.mask(&a, *w, *h, x + dx, y + dy, EMERALD);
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

/// A push button, the one every Phai screen has (the owner, 2026-12-06: "เปลี่ยน ทั้ง project ให้เป้นปุ่ม
/// เดียวกัน"): phai-surface's drop of water (`modern::drop_button`), the very function a Studio form's
/// button is drawn with, so a hand-made screen's button and a form's are the same to the pixel.
/// Slim (at most 30 high, in the middle of `r`), its words 13.5 and not bold; `primary`: emerald in
/// the water (the button that goes on); `on` false: it cannot be pressed yet, plain water and dim
/// words. Under the pointer a little more light.
fn push_button(c: &mut Canvas, look: &mut Look, r: Rect, words: &str, primary: bool, on: bool) {
    drop_at(c, look, r, primary && on, on);
    let size = 13.5;
    let w = look.width(words, size, false) as i32;
    let base = r.y + (r.h as f32 / 2.0 + size * 0.42).round() as i32;
    text(c, look, words, size, r.x + (r.w - w) / 2, base, if on { TEXT } else { (120, 155, 138) }, false);
}

/// The drop alone, for a button whose inside the screen draws itself (a disk with its icon):
/// `lit`, emerald in the water; `alive`, it lights under the pointer.
fn drop_at(c: &mut Canvas, look: &mut Look, r: Rect, lit: bool, alive: bool) {
    let k = if alive { sw(&cap_key(r)) } else { 0.0 };
    phai_surface::modern::drop_button(&mut Surface { c, look }, to_surface(r), lit, k);
}

/// A toast (ภาษาไทย (เกษมณี), a program removed): the same water as a button, words in the middle,
/// not bold, so nothing on the screen wears the old glowing capsule.
fn toast(c: &mut Canvas, look: &mut Look, r: Rect, words: &str) {
    drop_at(c, look, r, false, false);
    let w = look.width(words, 13.5, false) as i32;
    text(c, look, words, 13.5, r.x + (r.w - w) / 2, r.y + (r.h as f32 / 2.0 + 13.5 * 0.42).round() as i32, TEXT, false);
}

/// Draws the whole scene (inside the canvas's clip).
pub fn draw(c: &mut Canvas, look: &mut Look, s: &Scene) {
    SWELL.with(|m| *m.borrow_mut() = s.springs.map(|sp| sp.all.iter().map(|(k, v)| (k.clone(), v.pos)).collect()).unwrap_or_default());
    let (w, h) = (c.logical().w, c.logical().h);
    let wallpaper = look.wallpaper.clone();
    c.copy_from(&wallpaper);
    if let Some(l) = s.login {
        // nothing of the desktop shows, not a window, not a name in the menu bar
        draw_login(c, look, w, h, l, &s.when, s.thai);
        return;
    }
    // installing from the CD: the installer alone on the bamboo, no icons, dock or menu
    if !s.live {
        draw_desk_icons(c, look, s.live, s.pointer, s.icon_px, s.springs);
    }
    // windows, bottom to top
    for (i, win) in s.windows.iter().enumerate() {
        if !win.framed {
            // the program's own frame: a shadow and its picture, nothing stacked on it
            c.shadow(win.rect, FRAME_R, 22.0, 8, if win.active { 0.55 } else { 0.38 });
            if let Some((px, pw, src, bsrc)) = win.pic {
                c.picture_into(px, pw, bsrc, Rect::new(win.rect.x, win.rect.y, src.w, src.h), 0.0);
                draw_extras(c, &win.extras);
            }
            continue;
        }
        let f = frame(win.rect);
        c.shadow(f, FRAME_R, 22.0, 8, if win.active { 0.55 } else { 0.38 });
        // glass where the program's picture will not cover it: the title bar, or all of it when
        // the picture is see-through
        let keep = c.clip;
        if win.pic.is_some() && !win.clear {
            c.clip = c.clip.intersect(&Rect::new(f.x, f.y, f.w, title_h() + 2));
        }
        // Look 2: the menu bar's even frost (darker when not in front), its rim the bar's line
        // the whole window, frame and inside, is this frost: Phai's own windows draw nothing
        // solid over it, and a program's see-through buffer (phai-app's Ground::Clear) lets it show
        // (the owner, 2026-12-06: "พื้นหลังของโปรแกรม ก็ให้มัน โปร่งแสงด้วย")
        c.frost_round(f, FRAME_R, &look.frosted, if win.active { 0.5 } else { 0.62 });
        c.clip = keep;
        c.round(f, FRAME_R, |_, _, d| if d > -1.0 { EDGE } else { 0 });
        // the title in the middle, clear of the lights on the right
        let title = fit(look, win.title, 13.0, true, (win.rect.w - 96).max(0) as f32);
        let tw = look.width(&title, 13.0, true) as i32;
        let tx = (f.x + (f.w - tw) / 2).min(f.right() - 80 - tw).max(f.x + 12);
        text(c, look, &title, 13.0, tx, f.y + title_h() * 2 / 3, if win.active { TEXT } else { DIM }, true);
        let colors = [(255, 95, 87), (40, 200, 120), (254, 188, 46)];
        for k in 0..3 {
            let b0 = button(win.rect, k);
            let sw = s.springs.map(|sp| sp.get(&format!("light{i}.{k}"))).unwrap_or(0.0);
            let g = (sw * 2.0).round() as i32;
            let b = Rect::new(b0.x - g, b0.y - g, b0.w + 2 * g, b0.h + 2 * g);
            let hovered = s.hover.is_some_and(|(n, _)| n == i);
            let col = if win.active || hovered { colors[k as usize] } else { (80, 105, 92) };
            let (cx, cy) = (b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0);
            c.round(b, b.w as f32 / 2.0, |x, y, _| {
                let l = 1.0 - (((x as f32 - cx).powi(2) + (y as f32 - cy + 2.5).powi(2)).sqrt() / (7.0 + g as f32)).min(1.0);
                let add = (l * 60.0) as u16;
                rgba((col.0 as u16 + add).min(255) as u8, (col.1 as u16 + add).min(255) as u8, (col.2 as u16 + add).min(255) as u8, 240)
            });
            if hovered {
                let m = 0x70_000000u32 | 0x0C_1810;
                match k {
                    0 => {
                        for d in -2..=2 {
                            c.fill(Rect::new(b0.x + 5 + d, b0.y + 5 + d, 2, 2), m);
                            c.fill(Rect::new(b0.x + 5 + d, b0.y + 5 - d, 2, 2), m);
                        }
                    }
                    1 => {
                        c.fill(Rect::new(b0.x + 3, b0.y + 5, 6, 2), m);
                        c.fill(Rect::new(b0.x + 5, b0.y + 3, 2, 6), m);
                    }
                    _ => c.fill(Rect::new(b0.x + 3, b0.y + 5, 6, 2), m),
                }
            }
        }
        match win.pic {
            Some((px, pw, src, bsrc)) => {
                c.picture_into(px, pw, bsrc, Rect::new(win.rect.x, win.rect.y, src.w, src.h), FRAME_R);
                draw_extras(c, &win.extras);
            }
            None if win.setup.is_some() => draw_setup(c, look, win.rect, win.setup.unwrap_or(&Setup::default())),
            None if win.showcase => draw_showcase(c, look, win.rect),
            None if win.control.is_some() => draw_control(c, look, win.rect, win.control.unwrap_or(&phai_surface::Live::default())),
            None if win.settings.is_some() => draw_settings(c, look, win.rect, win.settings.unwrap_or(&Settings::default())),
            None if win.sudo.is_some() => draw_sudo(c, look, win.rect, win.sudo.unwrap_or(&Sudo::default())),
            None if win.server.is_some() => draw_server(c, look, win.rect, win.server.unwrap_or(&ServerView::default())),
            None => {
                let r = win.rect;
                let mut y = r.y + crate::shell::tx(32);
                for (n, l) in win.lines.iter().enumerate() {
                    let (size, col, bold) = if n == 0 { (18.0, TEXT, true) } else { (13.0, DIM, false) };
                    text(c, look, l, size, r.x + 20, y, col, bold);
                    y += crate::shell::tx(if n == 0 { 32 } else { 23 });
                }
            }
        }
        if win.active {
            c.round(f, FRAME_R, |_, _, d| if d > -1.2 { rgba(52, 211, 153, 60) } else { 0 });
        }
    }
    // windows on their way out, over the others
    draw_ghosts(c, &s.ghosts);
    // the menu bar
    let mb = menubar(w);
    c.glass(Rect::new(-20, -20, w + 40, menubar_h() + 20), 0.0, &look.frosted, 0.5, 0.0);
    c.fill(Rect::new(0, menubar_h() - 1, w, 1), EDGE);
    if s.menu.is_some() {
        c.round(mb.start, 6.0, |_, _, _| rgba(52, 211, 153, 60));
    }
    icon(c, look, "mark-18", mb.start.x + 6, (menubar_h() - 18) / 2, EMERALD);
    text(c, look, "ไผ่", 13.0, mb.start.x + 28, mb_base(), TEXT, false);
    if s.live {
        // the menu bar while installing: the mark, the clock and the language, nothing to open
        lang_mark(c, look, mb.lang.x + (mb.lang.w - 16) / 2, mb_icon_y(), s.thai, s.caps);
        let clock = format!("{} {} {}  {:02}:{:02}", DAYS_SHORT[s.when.weekday], s.when.day, MONTHS_SHORT[s.when.month], s.when.hour, s.when.minute);
        let cw = look.width(&clock, 13.0, false) as i32;
        text(c, look, &clock, 13.0, w - cw - 14, mb_base(), TEXT, false);
        if let Some(t) = s.toast {
            let tw = look.width(t, 13.5, false) as i32;
            let p = Rect::new((w - tw) / 2 - 18, menubar_h() + 14, tw + 36, 30);
            toast(c, look, p, t);
        }
        draw_cursor(c, s.cursor, s.pointer.0, s.pointer.1);
        return;
    }
    // the open windows as tabs, a click brings one forward; regular weight (the owner,
    // 2026-12-05: "font ก้ไม่ต้องเอา bold ด้วย")
    for (r, t) in tabs(w, s.tasks.len()).into_iter().zip(&s.tasks) {
        let (name, icon_name) = match &t.owner {
            Owner::App(j) => (apps()[*j].th, Some(apps()[*j].icon)),
            Owner::Other(_) => (t.title, None),
        };
        if t.active && !t.minimized {
            c.round(r, 6.0, |_, _, d| if d > -1.2 { rgba(150, 255, 200, 70) } else { rgba(52, 211, 153, 60) });
        } else {
            c.round(r, 6.0, |_, _, _| rgba(255, 255, 255, 12));
        }
        let mut tx = r.x + 8;
        if let Some(i) = icon_name {
            if app_icon(c, look, i, 16, r.x + 6, r.y + (r.h - 16) / 2, false) {
                tx = r.x + 27;
            }
        }
        let col = if t.minimized { (150, 160, 155) } else { TEXT };
        let a = fit(look, name, 12.0, false, (r.right() - 8 - tx) as f32);
        text(c, look, &a, 12.0, tx, mb_base(), col, false);
    }
    // the language indicator (blueprint 2.7): ก or A drawn as lines in its icon, not a font
    lang_mark(c, look, mb.lang.x + (mb.lang.w - 16) / 2, mb_icon_y(), s.thai, s.caps);
    if s.drives > 0 {
        c.round(mb.drive, 6.0, |_, _, d| if d > -1.2 { rgba(150, 255, 200, 70) } else { rgba(52, 211, 153, 26) });
        icon(c, look, "disk-16", mb.drive.x + 6, mb_icon_y(), EMERALD);
    }
    if let Some(b) = s.battery {
        let r = mb.battery;
        // the 16 px battery, its level filled inside: emerald, amber at 20 % or below
        let t = if b.charging { format!("{}% ชาร์จ", b.percent) } else { format!("{}%", b.percent) };
        // the icon and the words set from the battery's right end, so a larger text grows leftwards
        let x = r.right() - 20 - look.width(&t, 12.0, false) as i32 - 4;
        let low = b.percent <= 20 && !b.plugged;
        if b.charging {
            icon(c, look, "battery-charge-16", x, mb_icon_y(), TEXT);
        } else if low {
            icon(c, look, "battery-low-16", x, mb_icon_y(), (251, 191, 36));
        } else {
            icon(c, look, "battery-16", x, mb_icon_y(), TEXT);
            let fill = ((b.percent as i32 * 8) + 50) / 100;
            if fill > 0 {
                c.fill(Rect::new(x + 3, mb_icon_y() + 6, fill, 4), rgba(52, 211, 153, 255));
            }
        }
        text(c, look, &t, 12.0, x + 20, mb_base(), TEXT, false);
    }
    if let Some((v, muted)) = s.volume {
        let r = mb.sound;
        let col = if muted { (150, 160, 155) } else { TEXT };
        let speaker = if muted {
            "mute-16"
        } else {
            match v {
                0 => "sound-0-16",
                1..=33 => "sound-1-16",
                34..=66 => "sound-16",
                _ => "sound-3-16",
            }
        };
        icon(c, look, speaker, r.x + 4, mb_icon_y(), col);
        let t = if muted { "ปิด".to_string() } else { format!("{v}%") };
        text(c, look, &t, 12.0, r.x + 24, mb_base(), col, false);
    }
    let clock = format!("{} {} {}  {:02}:{:02}", DAYS_SHORT[s.when.weekday], s.when.day, MONTHS_SHORT[s.when.month], s.when.hour, s.when.minute);
    let cw = look.width(&clock, 13.0, false) as i32;
    text(c, look, &clock, 13.0, w - cw - 14, mb_base(), TEXT, false);
    if let Some(f) = s.notice.filter(|f| !f.is_empty()) {
        draw_notice(c, look, w, f);
    }
    // the dock
    // the dock: not while installing (the owner, 2026-12-03: "ตอนติดตั้ง ไม่ควรจะมี icon อะไรพวกนี้")
    if !s.live {
        let owners: Vec<Owner> = s.tasks.iter().map(|t| t.owner.clone()).collect();
        let more = extras(&owners);
        let d = dock(w, h, dock_apps(), more.len());
        // a dot under a program with windows open, bright when one of them is in front
        let dot = |c: &mut Canvas, r: Rect, owner: &Owner| {
            let (mut any, mut front) = (false, false);
            for t in s.tasks.iter().filter(|t| t.owner == *owner) {
                any = true;
                front |= t.active;
            }
            if any {
                let colour = if front { rgba(52, 211, 153, 255) } else { rgba(150, 205, 175, 200) };
                // no glass under it: a dark ring keeps it seen on any wallpaper
                c.round(Rect::new(r.x + r.w / 2 - 3, d.dock.bottom() - 7, 6, 6), 3.0, |_, _, _| rgba(0, 0, 0, 110));
                c.round(Rect::new(r.x + r.w / 2 - 2, d.dock.bottom() - 6, 4, 4), 2.0, |_, _, _| colour);
            }
            front
        };
        let swell = |key: String| s.springs.map(|sp| sp.get(&key)).unwrap_or(0.0);
        // balanced as a Mac's dock (the owner: "icon ตรง task bar มันใหญ่ไปมาก ขอสมดุลหน่อย"): the
        // icon under the pointer 1.5 times, its neighbours 1.3 and 1.1, and the row parts to make
        // room for them
        let n = d.apps.len();
        let ks: Vec<f32> = (0..n)
            .map(|i| {
                let at = |j: isize| if j >= 0 && (j as usize) < n { swell(format!("dock{j}")) } else { 0.0 };
                let i = i as isize;
                at(i) + 0.57 * (at(i - 1) + at(i + 1)) + 0.21 * (at(i - 2) + at(i + 2))
            })
            .collect();
        let sizes: Vec<i32> = ks.iter().map(|k| (34.0 * (1.0 + 0.5 * k)).round() as i32).collect();
        let extra: Vec<i32> = sizes.iter().map(|px| px - 34).collect();
        // no glass behind the icons (the owner, 2026-12-07: "ไม่ต้องมี card อะไรเลยตรงนี้"): each
        // icon stands on the wallpaper as it is (a shadow the shape of a square showed under a
        // round or open icon)
        let mut label: Option<(String, Rect)> = None;
        // the water drop: the tile under the pointer swells and lifts, springing
        let pins = pinned();
        for (i, r) in d.apps.iter().enumerate() {
            let over = r.contains(s.pointer.0, s.pointer.1);
            // tile i is the i-th pinned program
            let Some(&a) = pins.get(i) else { continue };
            let colour = if apps()[a].icon == "help" { "mark" } else { apps()[a].icon };
            let (k, px) = (ks[i], sizes[i]);
            let shift = (extra[..i].iter().sum::<i32>() - extra[i + 1..].iter().sum::<i32>()) / 2;
            let (ix, iy) = (r.x + (r.w - px) / 2 + shift, r.y + 4 - (px - 34) - (k.min(1.2) * 6.0) as i32);
            if !app_icon(c, look, colour, px, ix, iy, over) {
                icon(c, look, apps()[a].icon, r.x + 10, r.y + 10 - (k.min(1.2) * 6.0) as i32, if over { EMERALD } else { (215, 245, 228) });
            }
            dot(c, *r, &Owner::App(a));
            if over {
                label = Some((apps()[a].th.to_string(), *r));
            }
        }
        if !d.wins.is_empty() {
            let x = d.wins[0].x - 10;
            c.fill(Rect::new(x, d.dock.y + 12, 1, DOCK_H - 24), rgba(150, 255, 200, 60));
        }
        for (k, r) in d.wins.iter().enumerate() {
            let r = *r;
            let owner = &more[k];
            let over = r.contains(s.pointer.0, s.pointer.1);
            let active = dot(c, r, owner);
            let title = s.tasks.iter().find(|t| t.owner == *owner).map(|t| t.title).unwrap_or("");
            let k = swell(format!("dockw{k}"));
            let px = (34.0 * (1.0 + 0.5 * k)).round() as i32;
            let drawn = match owner {
                Owner::App(j) => app_icon(c, look, if apps()[*j].icon == "help" { "mark" } else { apps()[*j].icon }, px, r.x + (r.w - px) / 2, r.y + 4 - (px - 34) - (k.min(1.2) * 6.0) as i32, over),
                Owner::Other(_) => false,
            };
            if !drawn {
                // a program Phai has no picture for: its first letter, past a leading vowel (เ แ โ ใ ไ)
                let skip = title.char_indices().find(|(_, ch)| !matches!(ch, 'เ'..='ไ')).map(|(i, _)| i).unwrap_or(0);
                let rest = &title[skip..];
                let first: String = phai_font::shape::caret_stops(rest).get(1).map(|&e| rest[..e].to_string()).unwrap_or_default();
                let fw = look.width(&first, 20.0, true) as i32;
                text(c, look, &first, 20.0, r.x + (r.w - fw) / 2, r.y + 30, if over { EMERALD } else if active { TEXT } else { DIM }, true);
            }
            if over {
                let name = match owner {
                    Owner::App(j) => apps()[*j].th.to_string(),
                    Owner::Other(_) => title.to_string(),
                };
                label = Some((name, r));
            }
        }
        if let Some((t, r)) = label {
            let t = fit(look, &t, 12.0, false, 260.0);
            let tw = look.width(&t, 12.0, false) as i32;
            let p = Rect::new(r.x + r.w / 2 - tw / 2 - 10, d.dock.y - 30, tw + 20, 22);
            c.glass(p, 11.0, &look.frosted, 0.55, 0.2);
            text(c, look, &t, 12.0, p.x + 10, p.y + 15, TEXT, false);
        }
    }
    // the program panel (Windows 11's Start as the example)
    if let Some((query, sel)) = s.menu {
        let m = menu(query, s.menu_scroll, s.menu_cat, w, h);
        let shown = menu_apps(&m);
        // Look 2: standing on the dock, its corners round (the owner, 2026-12-06: "ให้มีมุม มนๆ ด้วย"),
        // frosted glass, its rim the menu bar's line
        c.shadow(m.panel, 16.0, 28.0, 10, 0.6);
        c.glass(m.panel, 16.0, &look.frosted, 0.5, 0.0);
        // still see-through, but the windows behind no more than a shadow under the names
        c.round(m.panel, 16.0, |_, _, d| if d > -1.0 { EDGE } else { rgba(6, 20, 13, 160) });
        // Look 2 inside too (the owner: "ข้างในก็แก้ด้วย"): a dark rounded field, its rim the bar's line
        c.round(m.search, 10.0, |_, _, d| if d > -1.0 { EDGE } else { rgba(0, 0, 0, 70) });
        icon(c, look, "search-16", m.search.x + 10, m.search.y + (m.search.h - 16) / 2, DIM);
        let qx = m.search.x + 32;
        if query.is_empty() {
            text(c, look, "ค้นหาโปรแกรม", 12.0, qx, m.search.y + m.search.h * 2 / 3, (100, 150, 125), false);
            c.fill(Rect::new(qx - 2, m.search.y + m.search.h / 4, 1, m.search.h / 2), rgba(52, 211, 153, 255));
        } else {
            let qw = text(c, look, query, 13.0, qx, m.search.y + m.search.h * 2 / 3, TEXT, false) as i32;
            c.fill(Rect::new(qx + qw + 1, m.search.y + m.search.h / 4, 1, m.search.h / 2), rgba(52, 211, 153, 255));
        }
        // the body, clipped to where it scrolls
        let outer = c.clip;
        c.clip = outer.intersect(&m.body);
        for (r, t) in &m.heads {
            text(c, look, t, 11.5, r.x, r.y + r.h * 3 / 4, DIM, true);
        }
        let colour_of = |i: usize| if apps()[i].icon == "help" { "mark" } else { apps()[i].icon };
        for (r, it) in &m.items {
            match *it {
                MenuItem::App(i) => {
                    let lit = shown.get(sel) == Some(&i);
                    if lit {
                        c.round(*r, 10.0, |_, _, _| rgba(52, 211, 153, 64));
                    } else if r.contains(s.pointer.0, s.pointer.1) {
                        c.round(*r, 10.0, |_, _, _| rgba(255, 255, 255, 18));
                    }
                    // the program's own colour icon at 32 px; its name under it, regular weight
                    // (the owner, 2026-12-05: "font ก้ไม่ต้องเอา bold ด้วย"), cut with … when too long
                    let ix = r.x + (r.w - 32) / 2;
                    if !app_icon(c, look, colour_of(i), 32, ix, r.y + 8, false) {
                        icon(c, look, apps()[i].icon, ix + 4, r.y + 12, if lit { EMERALD } else { TEXT });
                    }
                    let name = fit(look, apps()[i].th, 12.0, false, (r.w - 6) as f32);
                    let nw = look.width(&name, 12.0, false) as i32;
                    text(c, look, &name, 12.0, r.x + (r.w - nw) / 2, r.y + 44 + tx(14), TEXT, false);
                }
                MenuItem::Category(k) => {
                    // a card of the category's first four programs, its name inside it at the foot
                    // (Look 2's group card; the name never cut at the body's edge)
                    let card = *r;
                    let over = card.contains(s.pointer.0, s.pointer.1);
                    c.round(card, 12.0, |_, _, d| if d > -1.0 { EDGE } else { rgba(255, 255, 255, if over { 26 } else { 14 }) });
                    let mine: Vec<usize> = listed().into_iter().filter(|&i| category(apps()[i].cmd) == k).take(4).collect();
                    for (j, &i) in mine.iter().enumerate() {
                        let (gx, gy) = (card.x + card.w / 2 - 34 + (j as i32 % 2) * 40, card.y + 10 + (j as i32 / 2) * 32);
                        if !app_icon(c, look, colour_of(i), 28, gx, gy, false) {
                            icon(c, look, apps()[i].icon, gx + 2, gy + 2, TEXT);
                        }
                    }
                    let name = CATEGORIES[k];
                    let nw = look.width(name, 12.0, false) as i32;
                    text(c, look, name, 12.0, r.x + (r.w - nw) / 2, r.bottom() - 10, TEXT, false);
                }
                MenuItem::Back => {
                    c.round(*r, 8.0, |_, _, d| if d > -1.2 { rgba(150, 255, 200, 60) } else { rgba(52, 211, 153, 20) });
                    icon(c, look, "back-16", r.x + (r.w - 16) / 2, r.y + (r.h - 16) / 2, TEXT);
                }
                _ => {}
            }
        }
        if shown.is_empty() && !query.trim().is_empty() {
            let t = "ไม่พบโปรแกรมชื่อนี้";
            let tw = look.width(t, 13.0, false) as i32;
            text(c, look, t, 13.0, m.panel.x + (m.panel.w - tw) / 2, m.body.y + 60, DIM, false);
        }
        c.clip = outer;
        // the bottom row: the person, then lock, log out and power
        c.fill(Rect::new(m.panel.x + 1, m.person.y - 8, m.panel.w - 2, 1), EDGE);
        icon(c, look, "user-16", m.person.x + 2, m.person.y + (m.person.h - 16) / 2, EMERALD);
        let who = fit(look, if s.person.is_empty() { "ผู้ใช้" } else { s.person }, 12.0, false, (m.person.w - 30) as f32);
        text(c, look, &who, 12.0, m.person.x + 26, m.person.y + m.person.h * 2 / 3, TEXT, false);
        for (r, it) in &m.items {
            let (ic, col) = match it {
                MenuItem::Lock => ("key-16", TEXT),
                MenuItem::Logout => ("user-16", TEXT),
                MenuItem::Power => ("power-16", (248, 140, 140)),
                _ => continue,
            };
            if r.contains(s.pointer.0, s.pointer.1) {
                c.round(*r, 8.0, |_, _, _| rgba(52, 211, 153, 50));
            }
            icon(c, look, ic, r.x + (r.w - 16) / 2, r.y + (r.h - 16) / 2, col);
        }
    }
    if let Some(t) = s.toast {
        let tw = look.width(t, 13.5, false) as i32;
        // dropping in from under the menu bar, springing
        let k = if s.springs.is_some() { sw("@toast") } else { 1.0 };
        let r = Rect::new((w - tw) / 2 - 18, menubar_h() + 14 - ((1.0 - k) * 44.0) as i32, tw + 36, 30);
        toast(c, look, r, t);
    }
    if let Some(z) = s.snap_target {
        draw_snap_target(c, look, z);
    }
    if let Some(win) = s.snap_menu {
        draw_snap_menu(c, look, win, s.pointer);
    }
    if let Some(q) = s.quick {
        quick_panel(c, look, q, s.pointer);
    }
    if let Some((person, recent)) = s.phai_menu {
        draw_phai_menu(c, look, person, recent, s.pointer);
    }
    if let Some((cards, chosen)) = s.switcher {
        switcher(c, look, cards, chosen);
    }
    // the right-click menu, over everything
    if let Some((rows, at)) = s.ctx {
        draw_ctx(c, look, rows, at, s.pointer);
    }
    draw_cursor(c, s.cursor, s.pointer.0, s.pointer.1);
}

/// The installer window (ด7), in the same glass: what it shows.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// The two passwords shown as typed (an eye pressed).
    pub show: bool,
    /// ลองใช้ก่อน is offered (from the CD, the desktop not shown yet).
    pub try_first: bool,
    /// 6 this machine (its language, name, time zone, Thai keyboard: first, as the owner asked
    /// on 2026-12-08), 0 choose a disk, 4 the person, 1 installing, 2 done, 3 failed, 5 Phai is
    /// already on a disk (the CD left in after installing).
    pub page: u8,
    /// The disk Phai is already installed on, when the CD finds one.
    pub installed_on: Option<String>,
    /// (device, what a person reads).
    pub disks: Vec<(String, String)>,
    pub chosen: Option<usize>,
    pub agreed: bool,
    pub step: String,
    pub done: usize,
    pub total: usize,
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
    /// The time zone chosen on the first card: an index into [`ZONES`].
    pub zone: usize,
    /// The language chosen on the first card: 0 Thai, 1 English (the owner, 2026-12-08: "ภาษาอังกฤษ
    /// ต้องมีมาด้วยเลย เหมือนๆ กับ windows"). The installer speaks it at once; the installed machine
    /// keeps it as `language` in /etc/phai/desktop.conf.
    pub lang: u8,
    /// The Thai keyboard chosen on the first card: 0 Kedmanee, 1 Pattachote (applied at once).
    pub thai_layout: u8,
    pub field: usize,
    pub note: String,
}

/// The fields of the person's page, in order.
/// The fields of the person's page, in order: (Thai name, Thai hint, English name, English hint).
pub const PERSON_FIELDS: [(&str, &str, &str, &str); 4] = [
    ("ชื่อ", "ชื่อที่จะแสดง เขียนภาษาไทยได้", "Name", "The name shown; Thai is fine"),
    ("ชื่อเข้าระบบ", "ภาษาอังกฤษตัวเล็ก เช่น somchai", "User name", "Small English letters, e.g. somchai"),
    ("รหัสผ่าน", "อย่างน้อย 4 ตัว", "Password", "At least 4 characters"),
    ("รหัสผ่านอีกครั้ง", "ให้ตรงกับช่องบน", "Password again", "The same as above"),
];

/// The machine's name on the first card: `Setup::field_text`'s field number.
pub const MACHINE_FIELD: usize = 4;

/// The time zones the first card offers: (tz database name, Thai, English). Thailand's first, its
/// neighbours, then the places Thai offices most often work with; UTC last. tzdata is on both CDs.
pub const ZONES: [(&str, &str, &str); 23] = [
    ("Asia/Bangkok", "ประเทศไทย", "Thailand"),
    ("Asia/Vientiane", "ลาว", "Laos"),
    ("Asia/Phnom_Penh", "กัมพูชา", "Cambodia"),
    ("Asia/Yangon", "เมียนมา", "Myanmar"),
    ("Asia/Ho_Chi_Minh", "เวียดนาม", "Vietnam"),
    ("Asia/Kuala_Lumpur", "มาเลเซีย", "Malaysia"),
    ("Asia/Singapore", "สิงคโปร์", "Singapore"),
    ("Asia/Jakarta", "อินโดนีเซีย (จาการ์ตา)", "Indonesia (Jakarta)"),
    ("Asia/Manila", "ฟิลิปปินส์", "Philippines"),
    ("Asia/Shanghai", "จีน", "China"),
    ("Asia/Hong_Kong", "ฮ่องกง", "Hong Kong"),
    ("Asia/Taipei", "ไต้หวัน", "Taiwan"),
    ("Asia/Tokyo", "ญี่ปุ่น", "Japan"),
    ("Asia/Seoul", "เกาหลีใต้", "South Korea"),
    ("Asia/Kolkata", "อินเดีย", "India"),
    ("Asia/Dubai", "สหรัฐอาหรับเอมิเรตส์", "United Arab Emirates"),
    ("Europe/London", "สหราชอาณาจักร", "United Kingdom"),
    ("Europe/Berlin", "เยอรมนี", "Germany"),
    ("Europe/Paris", "ฝรั่งเศส", "France"),
    ("America/New_York", "สหรัฐอเมริกา (ตะวันออก)", "United States (Eastern)"),
    ("America/Los_Angeles", "สหรัฐอเมริกา (ตะวันตก)", "United States (Pacific)"),
    ("Australia/Sydney", "ออสเตรเลีย (ซิดนีย์)", "Australia (Sydney)"),
    ("UTC", "เวลาสากล (UTC)", "Coordinated Universal Time"),
];

impl Setup {
    /// The text of field `i` of the person's page.
    pub fn field_text(&mut self, i: usize) -> &mut String {
        match i {
            0 => &mut self.full_name,
            1 => &mut self.login,
            2 => &mut self.password,
            3 => &mut self.again,
            _ => &mut self.machine,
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
        if self.full_name.trim().is_empty() {
            return Some((0, self.say("ใส่ชื่อก่อน", "Type a name first")));
        }
        if !phai_install::answers::full_name_ok(self.full_name.trim()) {
            return Some((0, self.say("ชื่อยาวไม่เกิน 64 ตัว และไม่มี : หรือ ,", "A name of at most 64 characters, without : or ,")));
        }
        if !phai_install::answers::user_ok(&self.login) {
            return Some((1, self.say("ชื่อเข้าระบบ: ภาษาอังกฤษตัวเล็ก ขึ้นต้นด้วยตัวอักษร (ไม่ใช่ root หรือชื่อของระบบ)", "User name: small English letters, a letter first (not root or a system name)")));
        }
        if self.password.chars().count() < 4 {
            return Some((2, self.say("รหัสผ่านอย่างน้อย 4 ตัว", "A password of at least 4 characters")));
        }
        if self.password != self.again {
            return Some((3, self.say("รหัสผ่านสองช่องไม่ตรงกัน", "The two passwords are not the same")));
        }
        None
    }

    /// What is wrong with the first card (the machine's name), in the language chosen; None: ready.
    pub fn machine_problem(&self) -> Option<&'static str> {
        if self.machine.is_empty() {
            return Some(self.say("ตั้งชื่อเครื่องก่อน", "Give the computer a name first"));
        }
        if !phai_install::answers::hostname_ok(&self.machine) {
            return Some(self.say("ชื่อเครื่อง: ภาษาอังกฤษ ตัวเลข และ - ไม่เกิน 63 ตัว ไม่ขึ้นหรือลงท้ายด้วย -", "Computer name: English letters, digits and -, at most 63, not starting or ending with -"));
        }
        None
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
    Disk(usize),
    Agree,
    Start,
    Restart,
    Again,
    /// Phai is already installed: install again over it anyway.
    Reinstall,
    /// From the disk to the person's page.
    Next,
    /// ลองใช้ก่อน: try Phai from the CD before installing; the desktop comes.
    Try,
    /// Back to the disk.
    Back,
    /// A field of the person's page.
    Field(usize),
    /// The eye in a password field: both passwords shown or hidden.
    Eye,
    /// The first card's language: 0 Thai, 1 English.
    Lang(u8),
    /// The first card's Thai keyboard: 0 Kedmanee, 1 Pattachote.
    Layout(u8),
    /// The first card's time zone: the next one (true) or the one before.
    Zone(bool),
}

/// The owner's password, asked by Phai itself before a program runs as root (the person's own
/// programs never do): who is asked, for what, what they typed (in memory only), what is wrong.
#[derive(Debug, Clone, Default)]
pub struct Sudo {
    pub who: String,
    pub what: String,
    pub password: String,
    pub note: String,
    /// The password shown as typed (its eye pressed).
    pub show: bool,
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
    pub page: usize,
    pub data: crate::server::ServerData,
    /// The data has come at least once.
    pub read: bool,
    pub note: String,
    /// The last minute of the machine's work, for ประสิทธิภาพ.
    pub perf: crate::server::Perf,
    /// ออฟฟิศ: the first machine of the page shown (pages of [`OFFICE_ROWS`]), and the machine
    /// whose เอาออก was pressed once (a second press removes it).
    pub office_from: usize,
    pub confirm: Option<String>,
}

/// How many machines ออฟฟิศ shows at once (the rest a page further).
pub const OFFICE_ROWS: usize = 4;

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
pub const SERVER_ROLES: [(&str, &str); 4] = [
    ("แชร์ไฟล์", "โฟลเดอร์กลางของออฟฟิศ เปิดจาก Windows, Mac และ Phai Desktop ได้"),
    ("เครื่องพิมพ์กลาง", "ทุกเครื่องในออฟฟิศสั่งพิมพ์ผ่านเครื่องนี้"),
    ("เว็บเซิร์ฟเวอร์", "เว็บไซต์ภายในหรือหน้าเว็บของออฟฟิศ"),
    ("สำรองข้อมูลของเครื่องอื่น", "เครื่องในออฟฟิศสำรองไฟล์มาเก็บที่นี่ทุกคืน"),
];

/// Each role's name to phaid (`service-on`, `service-off`), in SERVER_ROLES' order.
pub const SERVER_ROLE_NAMES: [&str; 4] = ["files", "print", "web", "backup-others"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SrvCtl {
    Page(usize),
    Role(usize),
    BackupNow,
    Restart,
    Shutdown,
    /// ออฟฟิศ: a new PIN, the PIN closed, the machine in row i removed (pressed twice), the page
    /// of machines before or after.
    PinNew,
    PinCancel,
    Remove(usize),
    Machines(bool),
}

pub const SERVER_W: i32 = 860;
pub const SERVER_H: i32 = 540;

/// แชร์ไฟล์ (docs/smb.md ส6): on or off, the address to type in each kind of computer, then the
/// shares and who may use each, as many as fit above the form's button (the rest counted).
fn draw_shares(c: &mut Canvas, look: &mut Look, r: Rect, d: &crate::server::ServerData) {
    let (x, w) = (r.x, r.w);
    let host = d.name_time.first().map(|n| n.1.clone()).filter(|h| !h.is_empty()).unwrap_or_else(|| "phai-server".into());
    let green = (52, 211, 153);
    match d.roles.first().copied().flatten() {
        Some(true) => {
            c.round(Rect::new(x, r.y + 67, 10, 10), 5.0, |_, _, _| rgba(52, 211, 153, 255));
            text(c, look, "เปิดอยู่ เครื่องในออฟฟิศเปิดโฟลเดอร์ด้วยชื่อและรหัสผ่านของแต่ละคน", 14.0, x + 18, r.y + 76, green, false);
            let t = fit(look, &format!("Windows: พิมพ์ \\\\{host} ใน File Explorer · Mac และ Linux: smb://{host}.local"), 13.0, false, w as f32);
            text(c, look, &t, 13.0, x, r.y + 100, DIM, false);
        }
        Some(false) => {
            text(c, look, "ปิดอยู่ เปิดแล้วเครื่อง Windows, Mac และ Linux ในออฟฟิศเปิดโฟลเดอร์เหล่านี้ได้", 14.0, x, r.y + 76, DIM, false);
        }
        None => {
            text(c, look, "ถาม phaid ไม่ได้ หรือเครื่องนี้ยังไม่มีบริการแชร์ไฟล์", 14.0, x, r.y + 76, DIM, false);
        }
    }
    // below the form's button (share_toggle, 116-152 of the form)
    let top = r.y + 186;
    if d.shares.is_empty() {
        text(c, look, "ยังไม่มีโฟลเดอร์ที่แชร์", 14.0, x, top, TEXT, false);
        return;
    }
    // rows of 52 down to the note line (16 above the window's bottom)
    let room = ((r.bottom() - 40 - top + 14) / 52).max(1) as usize;
    let shown = if d.shares.len() > room { room - 1 } else { d.shares.len() };
    for (i, sh) in d.shares.iter().take(shown).enumerate() {
        let y = top + i as i32 * 52;
        icon(c, look, "folder-16", x, y - 13, EMERALD);
        let name = if sh.display.is_empty() || sh.display == sh.name { sh.name.clone() } else { format!("{} ({})", sh.display, sh.name) };
        let t = fit(look, &name, 15.0, true, (w - 30) as f32);
        text(c, look, &t, 15.0, x + 26, y, TEXT, true);
        let t = fit(look, &format!("{} · {}", sh.who, sh.dir), 13.0, false, (w - 30) as f32);
        text(c, look, &t, 13.0, x + 26, y + 22, DIM, false);
    }
    if shown < d.shares.len() {
        text(c, look, &format!("และอีก {} แชร์", d.shares.len() - shown), 13.0, x + 26, top + shown as i32 * 52, DIM, false);
    }
}

/// Where จัดการเซิร์ฟเวอร์'s controls are, for window content `r`.
pub fn server_controls(r: Rect, s: &ServerView) -> Vec<(Rect, SrvCtl)> {
    // the pages' rows and the backup and power buttons are the form's (server_manager.phf, designed
    // in Phai Studio); what each page lists stays here
    let mut v: Vec<(Rect, SrvCtl)> = Vec::new();
    let (x, w) = (r.x + 236, r.w - 260);
    if s.page == 2 {
        v.extend((0..SERVER_ROLES.len()).map(|i| (Rect::new(x + w - 120, r.y + 108 + i as i32 * 74, 110, 34), SrvCtl::Role(i))));
    }
    if s.page == 9 {
        if let Some(o) = &s.data.office {
            let shown = o.machines.len().saturating_sub(s.office_from).min(OFFICE_ROWS);
            v.extend((0..shown).map(|i| (Rect::new(x + w - 110, r.y + OFFICE_TOP + 14 + i as i32 * 38, 104, 30), SrvCtl::Remove(s.office_from + i))));
            if s.office_from > 0 {
                v.push((Rect::new(x, r.y + OFFICE_TOP + 14 + OFFICE_ROWS as i32 * 38, 110, 30), SrvCtl::Machines(false)));
            }
            if s.office_from + OFFICE_ROWS < o.machines.len() {
                v.push((Rect::new(x + w - 110, r.y + OFFICE_TOP + 14 + OFFICE_ROWS as i32 * 38, 104, 30), SrvCtl::Machines(true)));
            }
        }
    }
    v
}

/// ประสิทธิภาพ: four cards, each with the value now and the last minute as a glowing area, as a
/// task manager shows them: CPU, memory, network (received and sent), disk (read and written).
fn draw_perf(c: &mut Canvas, look: &mut Look, r: Rect, p: &crate::server::Perf) {
    use crate::server::{rate, PERF_SECONDS};
    let gap = 14;
    let (cw, ch) = ((r.w - gap) / 2, (r.h - gap) / 2);
    let last = |v: &[f64]| v.last().copied().unwrap_or(0.0);
    let cpu_now = p.cpu.last().copied().unwrap_or(0.0);
    let mem_now = p.mem.last().copied().unwrap_or(0.0);
    let scale = |a: &[f64], b: &[f64]| a.iter().chain(b).fold(1024.0f64, |m, x| m.max(*x)) * 1.15;
    let net_top = scale(&p.rx, &p.tx);
    let disk_top = scale(&p.read, &p.written);
    let cards: [(&str, String, String, Vec<f32>, Option<Vec<f32>>, (u8, u8, u8)); 4] = [
        ("ซีพียู", format!("{:.0}%", cpu_now * 100.0), format!("{} แกน", p.cpus), p.cpu.clone(), None, (52, 211, 153)),
        ("หน่วยความจำ", format!("{:.0}%", mem_now * 100.0), format!("ใช้ {} MiB จาก {} MiB", p.mem_used_kib / 1024, p.mem_total_kib / 1024), p.mem.clone(), None, (45, 180, 230)),
        ("เครือข่าย", rate(last(&p.rx)), format!("รับ {} · ส่ง {}", rate(last(&p.rx)), rate(last(&p.tx))), p.rx.iter().map(|x| (*x / net_top) as f32).collect(), Some(p.tx.iter().map(|x| (*x / net_top) as f32).collect()), (240, 165, 42)),
        ("ดิสก์", rate(last(&p.read) + last(&p.written)), format!("อ่าน {} · เขียน {}", rate(last(&p.read)), rate(last(&p.written))), p.read.iter().map(|x| (*x / disk_top) as f32).collect(), Some(p.written.iter().map(|x| (*x / disk_top) as f32).collect()), (190, 120, 240)),
    ];
    for (k, (title, now, sub, a, b, col)) in cards.iter().enumerate() {
        let card = Rect::new(r.x + (k as i32 % 2) * (cw + gap), r.y + (k as i32 / 2) * (ch + gap), cw, ch);
        c.round(card, 14.0, |_, _, d| if d > -1.4 { rgba(col.0, col.1, col.2, 90) } else { rgba(6, 18, 13, 235) });
        text(c, look, title, 14.0, card.x + 16, card.y + 26, DIM, true);
        let nw = look.width(now, 24.0, true) as i32;
        text(c, look, now, 24.0, card.right() - nw - 16, card.y + 32, *col, true);
        let t = fit(look, sub, 12.0, false, (card.w - 32) as f32);
        text(c, look, &t, 12.0, card.x + 16, card.y + 50, DIM, false);
        // the graph: grid lines, then the last minute from the left (oldest) to the right (now)
        let g = Rect::new(card.x + 16, card.y + 62, card.w - 32, card.h - 76);
        for i in 1..4 {
            c.fill(Rect::new(g.x, g.y + g.h * i / 4, g.w, 1), rgba(150, 255, 200, 18));
        }
        c.fill(Rect::new(g.x, g.bottom(), g.w, 1), rgba(150, 255, 200, 40));
        let step = g.w as f32 / (PERF_SECONDS - 1) as f32;
        let plot = |c: &mut Canvas, v: &[f32], col: (u8, u8, u8), area: bool| {
            let n = v.len();
            if n == 0 {
                return;
            }
            let x0 = g.right() as f32 - (n - 1) as f32 * step;
            // each column between two seconds, its height joined in a straight line
            for px in (x0.max(g.x as f32) as i32)..=g.right() {
                let f = (px as f32 - x0) / step;
                let i = (f.floor() as usize).min(n - 1);
                let j = (i + 1).min(n - 1);
                let t = (f - i as f32).clamp(0.0, 1.0);
                let val = (v[i] * (1.0 - t) + v[j] * t).clamp(0.0, 1.0);
                let top = g.bottom() - (val * g.h as f32) as i32;
                if area {
                    let hgt = g.bottom() - top;
                    for yy in 0..hgt {
                        // brighter near the line, fading to the floor
                        let a = 26 + (70 * (hgt - yy) / hgt.max(1)) as u8;
                        c.fill(Rect::new(px, top + yy, 1, 1), rgba(col.0, col.1, col.2, a));
                    }
                }
                c.fill(Rect::new(px, top - 1, 1, 2), rgba(col.0, col.1, col.2, 255));
            }
        };
        plot(c, a, *col, true);
        if let Some(b) = b {
            plot(c, b, (232, 255, 243), false);
        }
        if a.is_empty() {
            text(c, look, "กำลังวัด…", 13.0, g.x + 6, g.y + 22, DIM, false);
        }
    }
}

/// phai-display's canvas, Thai text and icons, lent to a form from Phai Studio (phai-surface).
pub struct Surface<'a> {
    pub c: &'a mut Canvas,
    pub look: &'a mut Look,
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
    fn icon(&mut self, name: &str, x: i32, y: i32, color: (u8, u8, u8)) {
        icon(self.c, self.look, name, x, y, color);
    }
    fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: phai_surface::Rect) {
        // at its own size (a web page at the screen's resolution): copied straight in
        if dest.w == w as i32 && dest.h == h as i32 {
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
    let ctl = server_controls(r, s);
    let (x, w) = (r.x + 236, r.w - 260);
    let d = &s.data;
    let rows = |c: &mut Canvas, look: &mut Look, y0: i32, rows: &[(String, String)]| {
        let mut y = y0;
        for (k, v) in rows {
            text(c, look, k, 14.0, x, y, DIM, false);
            let t = fit(look, v, 14.0, false, (w - 200) as f32);
            text(c, look, &t, 14.0, x + 200, y, TEXT, false);
            c.fill(Rect::new(x, y + 10, w, 1), rgba(150, 255, 200, 22));
            y += 34;
        }
        y
    };
    if !s.read {
        text(c, look, "กำลังอ่านข้อมูลเครื่อง…", 15.0, x, r.y + 100, DIM, false);
        return;
    }
    match s.page {
        0 => {
            let (word, col, ic) = match d.ok {
                Some(true) => ("ปกติ", EMERALD, "ok"),
                Some(false) => ("เตือน", (251, 191, 36), "warning"),
                None => ("ไม่ทราบ", (250, 170, 160), "error"),
            };
            let card = Rect::new(x, r.y + 70, w, 86);
            c.round(card, 14.0, |_, _, dd| if dd > -1.4 { rgba(col.0, col.1, col.2, 120) } else { rgba(col.0 / 6, col.1 / 6, col.2 / 6, 150) });
            icon(c, look, ic, card.x + 22, card.y + 31, col);
            text(c, look, word, 34.0, card.x + 60, card.y + 56, col, true);
            let sub = if d.warnings.is_empty() { "ทุกบริการทำงานตามปกติ".to_string() } else { d.warnings.join(" · ") };
            let t = fit(look, &sub, 14.0, false, (w - 220) as f32);
            text(c, look, &t, 14.0, card.x + 200, card.y + 50, TEXT, false);
            let y = rows(c, look, r.y + 190, &d.facts);
            text(c, look, "บริการ", 15.0, x, y + 10, TEXT, true);
            for (i, (name, on)) in d.services.iter().enumerate() {
                let (cx, cy) = (x + (i as i32 % 2) * (w / 2), y + 40 + (i as i32 / 2) * 28);
                c.round(Rect::new(cx, cy - 9, 10, 10), 5.0, |_, _, _| if *on { rgba(52, 211, 153, 255) } else { rgba(150, 160, 155, 200) });
                text(c, look, name, 13.0, cx + 18, cy, if *on { TEXT } else { DIM }, false);
            }
        }
        1 => draw_perf(c, look, Rect::new(x, r.y + 64, w, r.h - 80), &s.perf),
        2 => {
            text(c, look, "เลือกบริการที่เครื่องนี้จะทำให้ออฟฟิศ แต่ละบริการมีค่าเริ่มต้นที่ใช้ได้ทันที", 14.0, x, r.y + 72, DIM, false);
            for (b, k) in &ctl {
                if let SrvCtl::Role(i) = k {
                    let row = Rect::new(x, b.y - 14, w, 62);
                    c.round(row, 12.0, |_, _, dd| if dd > -1.2 { rgba(150, 255, 200, 50) } else { rgba(52, 211, 153, 14) });
                    text(c, look, SERVER_ROLES[*i].0, 16.0, x + 16, row.y + 26, TEXT, true);
                    let t = fit(look, SERVER_ROLES[*i].1, 13.0, false, (w - 170) as f32);
                    text(c, look, &t, 13.0, x + 16, row.y + 48, DIM, false);
                    // on: a green dot and เปิดอยู่ beside the name, the button turns it off (asked twice)
                    let on = d.roles.get(*i).copied().flatten() == Some(true);
                    if on {
                        let nx = x + 16 + look.width(SERVER_ROLES[*i].0, 16.0, true) as i32 + 14;
                        c.round(Rect::new(nx, row.y + 17, 10, 10), 5.0, |_, _, _| rgba(52, 211, 153, 255));
                        text(c, look, "เปิดอยู่", 13.0, nx + 16, row.y + 26, (52, 211, 153), false);
                    }
                    let asked = on && s.confirm.as_deref() == Some(SERVER_ROLE_NAMES[*i]);
                    push_button(c, look, *b, if asked { "ยืนยันปิด" } else if on { "ปิดใช้" } else { "เปิดใช้" }, !on || asked, true);
                }
            }
        }
        3 => {
            rows(c, look, r.y + 90, &d.network);
        }
        4 => {
            rows(c, look, r.y + 90, &d.name_time);
        }
        5 => {
            rows(c, look, r.y + 90, &d.users);
        }
        6 => {
            text(c, look, "ไฟล์สำรองใน /var/backups/phai (ทุกคืนเวลา 02:00 เก็บไว้ 7 วัน)", 14.0, x, r.y + 76, DIM, false);
            let mut y = r.y + 112;
            if d.backups.is_empty() {
                text(c, look, "ยังไม่มีไฟล์สำรอง", 14.0, x, y, TEXT, false);
            }
            for b in d.backups.iter().take(8) {
                icon(c, look, "backup-16", x, y - 13, EMERALD);
                let t = fit(look, b, 13.0, false, (w - 30) as f32);
                text(c, look, &t, 13.0, x + 26, y, TEXT, false);
                y += 30;
            }
        }
        7 => {
            let v = if d.version.is_empty() { "-".to_string() } else { d.version.clone() };
            rows(c, look, r.y + 90, &[("รุ่นของระบบ".into(), v), ("วิธีอัปเดต".into(), "เสียบ USB ที่มีไฟล์อัปเดตของไผ่ (ลงลายเซ็นแล้ว) หรือส่งจากหน้าเว็บ /phai/".into())]);
        }
        8 => {
            text(c, look, "งานที่เครื่องทำอยู่จะหยุด ถามรหัสผ่านเจ้าของเครื่องก่อนทุกครั้ง", 14.0, x, r.y + 100, DIM, false);
        }
        10 => draw_shares(c, look, Rect::new(x, r.y, w, r.h), d),
        _ => draw_office(c, look, r, s, &ctl),
    }
    if !s.note.is_empty() {
        let t = fit(look, &s.note, 13.0, false, (w - 10) as f32);
        text(c, look, &t, 13.0, x, r.bottom() - 16, (251, 205, 120), false);
    }
}

/// Where ออฟฟิศ's list of machines starts, below the PIN and its buttons.
const OFFICE_TOP: i32 = 286;

/// ออฟฟิศ: the PIN a Phai Desktop joins with (large, with the minutes it has left and its wrong
/// tries), and the machines that joined, a page at a time, each with เอาออก.
fn draw_office(c: &mut Canvas, look: &mut Look, r: Rect, s: &ServerView, ctl: &[(Rect, SrvCtl)]) {
    let (x, w) = (r.x + 236, r.w - 260);
    let Some(o) = &s.data.office else {
        text(c, look, "phai-link ไม่ได้ทำงานบนเครื่องนี้ เครื่องอื่นจึงยังเข้าร่วมออฟฟิศไม่ได้", 14.0, x, r.y + 90, (251, 205, 120), false);
        return;
    };
    let intro = fit(look, &format!("เครื่อง Phai Desktop เข้าร่วมออฟฟิศ {} ได้ที่ แผงควบคุม > ออฟฟิศ ของเครื่องนั้น", o.server), 13.0, false, w as f32);
    text(c, look, &intro, 13.0, x, r.y + 80, DIM, false);
    let card = Rect::new(x, r.y + 94, w, 104);
    c.round(card, 14.0, |_, _, d| if d > -1.4 { rgba(52, 211, 153, 110) } else { rgba(6, 30, 20, 150) });
    match &o.pin {
        Some((digits, secs, wrong)) => {
            // three and three, as people read a PIN aloud
            let shown = if digits.len() == 6 { format!("{} {}", &digits[..3], &digits[3..]) } else { digits.clone() };
            text(c, look, &shown, 40.0, card.x + 24, card.y + 62, EMERALD, true);
            let left = format!("ใช้ได้อีก {} นาที · ใช้ได้ครั้งเดียว", (secs + 59) / 60);
            text(c, look, &left, 13.0, card.x + 24, card.y + 88, TEXT, false);
            if *wrong > 0 {
                let t = format!("ใส่ผิดแล้ว {wrong} ครั้ง (ครบ 3 ครั้ง PIN นี้ใช้ไม่ได้)");
                let tw = look.width(&t, 13.0, false) as i32;
                text(c, look, &t, 13.0, card.right() - tw - 20, card.y + 88, (251, 205, 120), false);
            }
        }
        None => {
            text(c, look, "ยังไม่ได้เปิดรับเครื่องใหม่", 20.0, card.x + 24, card.y + 50, TEXT, true);
            text(c, look, "กด เปิดรับเครื่องใหม่ แล้วบอก PIN ที่ขึ้นตรงนี้กับคนที่เครื่องนั้น", 13.0, card.x + 24, card.y + 80, DIM, false);
        }
    }
    let head = format!("เครื่องในออฟฟิศ ({} เครื่อง)", o.machines.len());
    text(c, look, &head, 15.0, x, r.y + OFFICE_TOP, TEXT, true);
    if o.machines.is_empty() {
        text(c, look, "ยังไม่มีเครื่องเข้าร่วม", 13.0, x, r.y + OFFICE_TOP + 34, DIM, false);
    }
    for (b, k) in ctl {
        match k {
            SrvCtl::Remove(i) => {
                let Some((name, joined)) = o.machines.get(*i) else { continue };
                let row = Rect::new(x, b.y - 4, w, 38);
                c.fill(Rect::new(x, row.bottom() - 1, w, 1), rgba(150, 255, 200, 22));
                icon(c, look, "disk-16", x + 4, b.y + 7, EMERALD);
                let t = fit(look, name, 14.0, true, (w - 330) as f32);
                text(c, look, &t, 14.0, x + 30, b.y + 21, TEXT, true);
                let when = When::from_unix(*joined as i64);
                let since = format!("เข้าร่วมเมื่อ {} {} {}", when.day, MONTHS[when.month], when.year_be);
                text(c, look, &since, 12.0, x + w - 300, b.y + 20, DIM, false);
                let sure = s.confirm.as_deref() == Some(name.as_str());
                push_button(c, look, *b, if sure { "ยืนยันเอาออก" } else { "เอาออก" }, sure, true);
            }
            SrvCtl::Machines(next) => push_button(c, look, *b, if *next { "ถัดไป" } else { "ก่อนหน้า" }, false, true),
            _ => {}
        }
    }
    if o.machines.len() > OFFICE_ROWS {
        let t = format!("{}-{} จาก {}", s.office_from + 1, (s.office_from + OFFICE_ROWS).min(o.machines.len()), o.machines.len());
        let tw = look.width(&t, 12.0, false) as i32;
        text(c, look, &t, 12.0, x + (w - tw) / 2, r.y + OFFICE_TOP + 34 + OFFICE_ROWS as i32 * 38, DIM, false);
    }
}

pub const SUDO_W: i32 = 440;
pub const SUDO_H: i32 = 240;

/// Where the password window's controls are, for window content `r`.
pub fn sudo_controls(r: Rect) -> Vec<(Rect, SudoCtl)> {
    vec![
        (eye_rect(Rect::new(r.x + 24, r.y + 104, r.w - 48, 34)), SudoCtl::Eye),
        (Rect::new(r.x + 24, r.y + 104, r.w - 48, 34), SudoCtl::Field),
        (Rect::new(r.x + 24, r.bottom() - 52, 120, 34), SudoCtl::Cancel),
        (Rect::new(r.right() - 144, r.bottom() - 52, 120, 34), SudoCtl::Ok),
    ]
}

fn draw_sudo(c: &mut Canvas, look: &mut Look, r: Rect, s: &Sudo) {
    icon(c, look, "user", r.x + 22, r.y + 20, (251, 191, 36));
    text(c, look, "ยืนยันว่าเป็นเจ้าของเครื่อง", 18.0, r.x + 56, r.y + 38, TEXT, true);
    let line = fit(look, &format!("ใส่รหัสผ่านของ {} เพื่อเปิด{}", s.who, s.what), 13.0, false, (r.w - 80) as f32);
    text(c, look, &line, 13.0, r.x + 56, r.y + 62, DIM, false);
    text(c, look, "สิ่งที่เปิดจะทำได้ทุกอย่างกับเครื่องนี้", 12.0, r.x + 56, r.y + 82, (251, 205, 120), false);
    for (b, k) in sudo_controls(r) {
        match k {
            SudoCtl::Field => {
                c.round(b, 9.0, |_, _, d| if d > -1.4 { rgba(52, 211, 153, 220) } else { rgba(0, 0, 0, 110) });
                draw_secret(c, look, b, &s.password, s.show, true, b.x + 12);
            }
            SudoCtl::Eye => {}
            SudoCtl::Cancel | SudoCtl::Ok => {
                let on = k == SudoCtl::Cancel || !s.password.is_empty();
                let label = if k == SudoCtl::Ok { "ตกลง" } else { "ยกเลิก" };
                push_button(c, look, b, label, k == SudoCtl::Ok, on);
            }
        }
    }
    if !s.note.is_empty() {
        text(c, look, &s.note, 13.0, r.x + 24, r.y + 160, (250, 170, 160), false);
    }
}

pub const SETUP_W: i32 = 560;
pub const SETUP_H: i32 = 360;

/// Where the installer's controls are, for window content `r`.
pub fn setup_controls(r: Rect, s: &Setup) -> Vec<(Rect, Ctl)> {
    let button = Rect::new(r.right() - 164, r.bottom() - 54, 144, 34);
    match s.page {
        0 => {
            let mut v: Vec<(Rect, Ctl)> = (0..s.disks.len().min(4)).map(|i| (Rect::new(r.x + 20, r.y + 116 + i as i32 * 38, r.w - 40, 34), Ctl::Disk(i))).collect();
            v.push((Rect::new(r.x + 20, r.bottom() - 98, r.w - 40, 30), Ctl::Agree));
            v.push((Rect::new(r.x + 20, r.bottom() - 54, 120, 34), Ctl::Back));
            v.push((button, Ctl::Next));
            v
        }
        6 => {
            // this machine: the language, its name, the time zone, the Thai keyboard; ลองใช้ก่อน here
            // (the first thing seen), ถัดไป to the disk
            let rows = setup_rows(r);
            let mut v: Vec<(Rect, Ctl)> = (0..2).map(|k| (segment(pill(rows[0]), 2, k), Ctl::Lang(k as u8))).collect();
            v.push((rows[1], Ctl::Field(MACHINE_FIELD)));
            v.push((Rect::new(rows[2].x, rows[2].y, 34, 34), Ctl::Zone(false)));
            v.push((Rect::new(rows[2].right() - 34, rows[2].y, 34, 34), Ctl::Zone(true)));
            v.extend((0..2).map(|k| (segment(pill(rows[3]), 2, k), Ctl::Layout(k as u8))));
            if s.try_first {
                v.push((Rect::new(r.x + 20, r.bottom() - 54, 130, 34), Ctl::Try));
            }
            v.push((button, Ctl::Next));
            v
        }
        4 => {
            // the passwords' eyes first (inside their fields), then the fields
            let mut v: Vec<(Rect, Ctl)> = (2..4).map(|i| (eye_rect(setup_rows(r)[i]), Ctl::Eye)).collect();
            v.extend((0..PERSON_FIELDS.len()).map(|i| (setup_rows(r)[i], Ctl::Field(i))));
            v.push((Rect::new(r.x + 20, r.bottom() - 54, 120, 34), Ctl::Back));
            v.push((button, Ctl::Start));
            v
        }
        2 => vec![(button, Ctl::Restart)],
        5 => vec![(Rect::new(r.x + 20, r.bottom() - 54, 150, 34), Ctl::Reinstall), (button, Ctl::Restart)],
        3 => vec![(button, Ctl::Again)],
        _ => vec![],
    }
}

/// The rows of the first card and the person's page, for window content `r`: where each field
/// or choice is, its label to the left.
pub fn setup_rows(r: Rect) -> [Rect; 4] {
    std::array::from_fn(|k| Rect::new(r.x + 170, r.y + 92 + k as i32 * 44, r.w - 194, 34))
}

/// A two-way choice's pill in its row.
fn pill(row: Rect) -> Rect {
    Rect::new(row.x, row.y, row.w.min(240), row.h)
}

/// Segment `k` of `n` in a pill, as [`look2::segmented`] draws it.
fn segment(pill: Rect, n: i32, k: i32) -> Rect {
    let w = (pill.w - 4) / n;
    Rect::new(pill.x + 2 + k * w, pill.y + 2, w, pill.h - 4)
}

/// A water-drop glass tube with emerald liquid in it, `k` full (0..1), flowing with time `phase`
/// (seconds): a wave along the liquid's edge, light sweeping across it, a gloss on top.
/// The boot screen over what `c` has (its green ground), as the owner asked (2026-12-05: "สกรีน
/// สีเขียวๆ แล้วมี progress bar ว่าโหลดได้กี่ %", "ด้านล่างก็มีสถานะ บอกว่ากำลังทำอะไรอยู่"): the mark in
/// the middle, under it the liquid bar and its percent, the status in Thai at the bottom.
/// `glass` draws the bar as glass over `look.frosted` (which must be the ground blurred), else flat.
pub fn boot_screen(c: &mut Canvas, look: &mut Look, k: f32, phase: f32, status: &str, step: &str, failed: &[String], mark_px: i32, glass: bool) {
    let (w, h) = (c.logical().w, c.logical().h);
    // the mark a little above the middle; under it the bar, its percent, what is being done (Thai)
    // and, quieter, the step's own name (the owner: "ไม่เห็นว่า load อะไรอยุ่บ้างเห้นแค่ %")
    let mx = (w - mark_px) / 2;
    let my = h / 2 - mark_px + mark_px / 6 - 20;
    if !app_icon(c, look, "mark", mark_px, mx, my, false) {
        icon(c, look, "mark", mx, my, TEXT);
    }
    let bw = (w / 4).clamp(240, 420);
    let bar = Rect::new((w - bw) / 2, my + mark_px + 40, bw, 14);
    if glass {
        liquid_bar(c, look, bar, k, phase);
    } else {
        c.round(bar, 7.0, |_, _, _| rgba(255, 255, 255, 46));
        let fill = Rect::new(bar.x, bar.y, ((bar.w as f32 * k.clamp(0.0, 1.0)) as i32).max(bar.h), bar.h);
        c.round(fill, 7.0, |_, _, _| rgba(255, 255, 255, 235));
    }
    let pct = format!("{}%", (k.clamp(0.0, 1.0) * 100.0).round() as i32);
    let pw = look.width(&pct, 15.0, false) as i32;
    text(c, look, &pct, 15.0, (w - pw) / 2, bar.bottom() + 28, TEXT, false);
    let sw = look.width(status, 16.0, false) as i32;
    text(c, look, status, 16.0, (w - sw) / 2, bar.bottom() + 62, TEXT, false);
    if !step.is_empty() {
        let tw = look.width(step, 12.0, false) as i32;
        text(c, look, step, 12.0, (w - tw) / 2, bar.bottom() + 84, (150, 190, 170), false);
    }
    // what did not start, in amber: the last two, and how many more (the boot goes on)
    let shown: Vec<String> = failed.iter().rev().take(2).rev().cloned().chain((failed.len() > 2).then(|| format!("และอีก {} อย่าง", failed.len() - 2))).collect();
    for (i, f) in shown.iter().enumerate() {
        let fw = look.width(f, 13.0, false) as i32;
        text(c, look, f, 13.0, (w - fw) / 2, bar.bottom() + 116 + i as i32 * 22, AMBER, false);
    }
}

/// The notice of steps that did not start (the owner, 2026-12-05: "ถ้าโหลดไม่ผ่าน แล้วทำยังไง?"): a
/// card at the top right under the menu bar, and its two buttons (ดูรายละเอียด, ปิด).
pub fn notice_layout(w: i32) -> (Rect, Rect, Rect) {
    let card = Rect::new(w - 372, menubar_h() + 10, 360, 124);
    let details = Rect::new(card.x + 20, card.bottom() - 46, 150, 32);
    let close = Rect::new(card.right() - 100, card.bottom() - 46, 80, 32);
    (card, details, close)
}

fn draw_notice(c: &mut Canvas, look: &mut Look, w: i32, failed: &[String]) {
    let (card, details, close) = notice_layout(w);
    c.shadow(card, 14.0, 20.0, 6, 0.45);
    c.glass(card, 14.0, &look.frosted, 0.6, 0.1);
    c.round(card, 14.0, |_, _, d| if d > -1.2 { rgba(251, 191, 36, 110) } else { 0 });
    text(c, look, "บางอย่างเริ่มไม่สำเร็จ", 15.0, card.x + 20, card.y + 30, AMBER, false);
    let names = fit(look, &failed.join(", "), 13.0, false, (card.w - 40) as f32);
    text(c, look, &names, 13.0, card.x + 20, card.y + 54, TEXT, false);
    push_button(c, look, details, "ดูรายละเอียด", true, true);
    push_button(c, look, close, "ปิด", false, true);
}

/// Amber, for what went wrong (on the boot screen and its trouble page).
pub const AMBER: (u8, u8, u8) = (251, 191, 36);

/// The boot screen's trouble page (the owner, 2026-12-05: "ถ้าโหลดไม่ผ่าน แล้วทำยังไง?", "ทำทั้งสามข้อเลย"):
/// drawn by phai-splash when the desktop does not come: what went wrong, in Thai, and the keys
/// that do something about it. `title` says what happened; `failed`, the steps that did not start;
/// `live`, from the CD (no recovery entry to start once: hold Shift).
pub fn boot_trouble(c: &mut Canvas, look: &mut Look, title: &str, failed: &[String], live: bool) {
    let (w, h) = (c.logical().w, c.logical().h);
    let card = Rect::new((w - 560.min(w - 40)) / 2, (h - 330) / 2, 560.min(w - 40), 330);
    c.glass(card, 18.0, &look.frosted, 0.62, 0.1);
    c.round(card, 18.0, |_, _, d| if d > -1.2 { rgba(251, 191, 36, 120) } else { 0 });
    let x = card.x + 28;
    app_icon(c, look, "mark", 32, x, card.y + 22, false);
    text(c, look, title, 20.0, x + 46, card.y + 48, AMBER, false);
    let what = if failed.is_empty() { "ไม่มีส่วนใดแจ้งว่าเริ่มไม่สำเร็จ รายละเอียดอยู่ในข้อความของระบบ".to_string() } else { format!("ที่เริ่มไม่สำเร็จ: {}", failed.join(", ")) };
    let what = fit(look, &what, 14.0, false, (card.w - 56) as f32);
    text(c, look, &what, 14.0, x, card.y + 92, TEXT, false);
    let rows: [(&str, &str); 3] = [
        ("Enter", "ลองเข้าเดสก์ท็อปอีกครั้ง"),
        ("R", if live { "เริ่มเครื่องใหม่ แล้วกด Shift ค้างไว้ เลือก recovery" } else { "เริ่มเครื่องใหม่แบบกู้ระบบ (recovery)" }),
        ("Ctrl+Alt+F2", "ดูข้อความของระบบ"),
    ];
    for (i, (k, say)) in rows.iter().enumerate() {
        let y = card.y + 140 + i as i32 * 46;
        let kw = look.width(k, 14.0, false) as i32 + 24;
        let pill = Rect::new(x, y - 22, kw, 32);
        c.round(pill, 16.0, |_, _, d| if d > -1.2 { rgba(150, 255, 200, 90) } else { rgba(52, 211, 153, 40) });
        text(c, look, k, 14.0, x + 12, y, TEXT, false);
        let s = fit(look, say, 15.0, false, (card.right() - 28 - (x + 150)) as f32);
        text(c, look, &s, 15.0, x + 150, y, TEXT, false);
    }
    text(c, look, "บันทึกการเริ่มระบบ: /var/log/phai-init.log", 12.0, x, card.bottom() - 22, (150, 190, 170), false);
}

pub fn liquid_bar(c: &mut Canvas, look: &Look, bar: Rect, k: f32, phase: f32) {
    let rad = bar.h as f32 / 2.0;
    // the tube: frosted glass, darker inside, a bright rim
    c.glass(bar, rad, &look.frosted, 0.62, 0.0);
    c.round(bar, rad, |_, y, d| {
        if d > -1.3 {
            rgba(150, 255, 200, 90)
        } else {
            // a shade inside the top, as in a glass tube
            let t = (y as f32 - bar.y as f32) / bar.h as f32;
            rgba(0, 8, 4, (110.0 * (1.0 - t)) as u8)
        }
    });
    let inner = bar.grow(-3);
    let edge = inner.x as f32 + (inner.w as f32 * k.clamp(0.0, 1.0)).max(inner.h as f32);
    let (top, h) = (inner.y as f32, inner.h as f32);
    let sweep = inner.x as f32 + ((phase * 0.6).fract() * 1.6 - 0.3) * inner.w as f32;
    let ir = inner.h as f32 / 2.0;
    c.round_at(inner, ir, |xf, yf, d| {
        // the liquid's edge waves, as water in a tube
        let wave = (yf / 2.6 + phase * 7.0).sin() * 2.2 + (yf / 1.3 - phase * 4.0).sin() * 0.8;
        if xf > edge + wave || d > 0.0 {
            return 0;
        }
        let t = ((xf - inner.x as f32) / (edge - inner.x as f32).max(1.0)).clamp(0.0, 1.0);
        let v = (yf - top) / h;
        // deep emerald to bright, lighter toward the top (the gloss), the light sweeping through
        let gloss = (1.0 - (v / 0.45).min(1.0)).powi(2) * 0.55;
        let band = (1.0 - ((xf - sweep) / 46.0).abs()).max(0.0).powi(2) * 0.45;
        let lit = gloss + band;
        let base = (16.0 + 40.0 * t, 140.0 + 75.0 * t, 98.0 + 55.0 * t);
        let ch = |b: f32| (b + (255.0 - b) * lit).min(255.0) as u8;
        rgba(ch(base.0), ch(base.1), ch(base.2), 255)
    });
    // bubbles rising in the liquid
    for i in 0..5 {
        let fx = ((i as f32 * 0.37 + 0.11).fract() * 0.9 + 0.05) * (edge - inner.x as f32 - 8.0);
        let bx = inner.x as f32 + 4.0 + fx;
        let by = inner.bottom() as f32 - ((phase * (0.7 + i as f32 * 0.13) + i as f32 * 0.29).fract()) * h;
        if bx + 4.0 < edge {
            let b = Rect::new(bx as i32, by as i32 - 2, 4, 4);
            c.round(b, 2.0, |_, _, _| rgba(220, 255, 236, 120));
        }
    }
}

fn draw_setup(c: &mut Canvas, look: &mut Look, r: Rect, s: &Setup) {
    let ctl = setup_controls(r, s);
    // the button that goes on is emerald; back and the second choice are plain water
    let button = |c: &mut Canvas, look: &mut Look, b: Rect, label: &str, on: bool| push_button(c, look, b, label, true, on);
    let plain = |c: &mut Canvas, look: &mut Look, b: Rect, label: &str| push_button(c, look, b, label, false, true);
    let t = |th: &'static str, en: &'static str| s.say(th, en);
    let edition = if server() { "Phai Server" } else { "Phai Desktop" };
    // a field: its box, the text typed or its hint, the caret when typed into
    let field = |c: &mut Canvas, look: &mut Look, b: Rect, on: bool, raw: &str, hint: &str, dots: usize| {
        c.round(b, 9.0, |_, _, d| if d > -1.4 { if on { rgba(52, 211, 153, 220) } else { rgba(150, 255, 200, 50) } } else { rgba(0, 0, 0, 110) });
        // a password is drawn as dots, one a letter (no font needed)
        let dots = dots.min(((b.w - 30) / 12) as usize) as i32;
        let tx = b.x + 12;
        let end = if dots > 0 {
            for k in 0..dots {
                c.round(Rect::new(tx + k * 12, b.y + 13, 8, 8), 4.0, |_, _, _| rgba(232, 255, 243, 235));
            }
            (tx + dots * 12) as f32
        } else if raw.is_empty() {
            if !on {
                text(c, look, hint, 13.0, tx, b.y + 22, (95, 140, 118), false);
            }
            tx as f32
        } else {
            let f = fit(look, raw, 14.0, false, (b.w - 28) as f32);
            tx as f32 + text(c, look, &f, 14.0, tx, b.y + 22, TEXT, false)
        };
        if on {
            c.fill(Rect::new(end as i32 + 2, b.y + 8, 2, 19), rgba(52, 211, 153, 255));
        }
    };
    // what is wrong, in amber, in place of the title's second line
    let second = |c: &mut Canvas, look: &mut Look, line: &str| {
        let (words, col) = if s.note.is_empty() { (line, DIM) } else { (s.note.as_str(), (251, 205, 120)) };
        let f = fit(look, words, 13.0, false, (r.right() - 24 - (r.x + 56)) as f32);
        text(c, look, &f, 13.0, r.x + 56, r.y + 64, col, false);
    };
    match s.page {
        6 => {
            icon(c, look, "settings", r.x + 22, r.y + 20, EMERALD);
            text(c, look, t("เครื่องนี้", "This computer"), 20.0, r.x + 56, r.y + 40, TEXT, true);
            let m = if s.machine.is_empty() { "…" } else { s.machine.as_str() };
            let lan = if s.lang == 1 { format!("Other computers on the network see it as \\\\{m} and {m}.local") } else { format!("เครื่องอื่นในวงแลนเห็นเครื่องนี้เป็น \\\\{m} และ {m}.local") };
            second(c, look, &lan);
            let rows = setup_rows(r);
            let labels = [t("ภาษา", "Language"), t("ชื่อเครื่อง", "Computer name"), t("เขตเวลา", "Time zone"), t("แป้นพิมพ์ไทย", "Thai keyboard")];
            for (k, l) in labels.iter().enumerate() {
                let on = k == 1;
                text(c, look, l, 14.0, r.x + 24, rows[k].y + 22, if on { TEXT } else { DIM }, on);
            }
            // each language's name in itself, as Windows lists them
            look2::segmented(c, look, pill(rows[0]), &["ไทย", "English"], s.lang.min(1) as usize);
            field(c, look, rows[1], true, &s.machine, t("ภาษาอังกฤษ ตัวเลข และ - เช่น office-1", "English letters, digits and -, e.g. office-1"), 0);
            // the zone: a box with a step back and a step on, its name and its tz name
            let z = rows[2];
            c.round(z, 9.0, |_, _, d| if d > -1.4 { rgba(150, 255, 200, 50) } else { rgba(0, 0, 0, 110) });
            for (b, k) in &ctl {
                if let Ctl::Zone(on) = k {
                    c.round(b.grow(-3), 7.0, |_, _, _| rgba(255, 255, 255, 22));
                    icon(c, look, if *on { "forward-16" } else { "back-16" }, b.x + 9, b.y + 9, TEXT);
                }
            }
            let (tz, th, en) = ZONES[s.zone.min(ZONES.len() - 1)];
            let room = (z.w - 2 * 34 - 24) as f32;
            let name = fit(look, if s.lang == 1 { en } else { th }, 14.0, false, room);
            let nw = text(c, look, &name, 14.0, z.x + 44, z.y + 22, TEXT, false);
            let tw = look.width(tz, 12.0, false);
            if nw + 12.0 + tw <= room {
                text(c, look, tz, 12.0, z.right() - 44 - tw as i32, z.y + 22, DIM, false);
            }
            look2::segmented(c, look, pill(rows[3]), &[t("เกษมณี", "Kedmanee"), t("ปัตตะโชติ", "Pattachote")], s.thai_layout.min(1) as usize);
            for (b, k) in &ctl {
                match k {
                    Ctl::Try => plain(c, look, *b, t("ลองใช้ก่อน", "Try it first")),
                    Ctl::Next => button(c, look, *b, t("ถัดไป", "Next"), s.machine_problem().is_none()),
                    _ => {}
                }
            }
        }
        0 => {
            icon(c, look, "install", r.x + 22, r.y + 20, EMERALD);
            let title = if s.lang == 1 { format!("Install {edition} on this computer") } else { format!("ติดตั้ง {edition} ลงเครื่องนี้") };
            text(c, look, &title, 20.0, r.x + 56, r.y + 40, TEXT, true);
            second(c, look, t("ใช้ของในแผ่นนี้ทั้งหมด ไม่ต้องต่ออินเทอร์เน็ต ใช้เวลาไม่กี่นาที", "Everything comes from this disc: no internet needed, a few minutes"));
            text(c, look, t("เลือกดิสก์", "Choose a disk"), 14.0, r.x + 24, r.y + 104, TEXT, true);
            if s.disks.is_empty() {
                text(c, look, t("ไม่พบดิสก์ที่ติดตั้งได้ (ต้องมีอย่างน้อย 2 GB และไม่ได้ใช้อยู่)", "No disk to install on (it needs 2 GB or more, not in use)"), 13.0, r.x + 24, r.y + 140, (251, 191, 36), false);
            }
            for (b, k) in &ctl {
                match k {
                    Ctl::Disk(i) => {
                        // a choice, as a form's buttons of class `choice`: the one chosen is emerald water
                        let on = s.chosen == Some(*i);
                        drop_at(c, look, *b, on, true);
                        icon(c, look, "disk-16", b.x + 14, b.y + (b.h - 16) / 2, if on { TEXT } else { DIM });
                        let f = fit(look, &s.disks[*i].1, 13.5, false, (b.w - 54) as f32);
                        text(c, look, &f, 13.5, b.x + 40, b.y + (b.h as f32 / 2.0 + 13.5 * 0.42).round() as i32, TEXT, false);
                    }
                    Ctl::Agree => {
                        let bx = Rect::new(b.x + 4, b.y + 7, 16, 16);
                        c.round(bx, 4.0, |_, _, d| if d > -1.2 { rgba(251, 191, 36, 200) } else if s.agreed { rgba(251, 191, 36, 220) } else { rgba(0, 0, 0, 80) });
                        if s.agreed {
                            for k in 0..4 {
                                c.fill(Rect::new(bx.x + 3 + k, bx.y + 7 + k, 2, 2), rgba(20, 30, 10, 255));
                            }
                            for k in 0..6 {
                                c.fill(Rect::new(bx.x + 6 + k, bx.y + 10 - k, 2, 2), rgba(20, 30, 10, 255));
                            }
                        }
                        text(c, look, t("ลบทุกอย่างบนดิสก์ที่เลือก ข้อมูลเดิมจะหายหมด", "Erase everything on the chosen disk: what is on it will be lost"), 14.0, b.x + 30, b.y + 21, (251, 205, 120), false);
                    }
                    Ctl::Next => button(c, look, *b, t("ถัดไป", "Next"), s.chosen.is_some() && s.agreed),
                    Ctl::Back => plain(c, look, *b, t("ย้อนกลับ", "Back")),
                    _ => {}
                }
            }
        }
        4 => {
            icon(c, look, "user", r.x + 22, r.y + 20, EMERALD);
            text(c, look, t("ผู้ใช้เครื่องนี้", "Who uses this computer"), 20.0, r.x + 56, r.y + 40, TEXT, true);
            second(c, look, t("โปรแกรมทั้งหมดทำงานในชื่อนี้ ไม่ใช่ผู้ดูแลระบบ (root)", "Every program runs as this person, not as the administrator (root)"));
            for (b, k) in &ctl {
                match k {
                    Ctl::Field(i) => {
                        let on = s.field == *i;
                        let (th, th_hint, en, en_hint) = PERSON_FIELDS[*i];
                        text(c, look, t(th, en), 14.0, r.x + 24, b.y + 22, if on { TEXT } else { DIM }, on);
                        let raw = match i {
                            0 => s.full_name.as_str(),
                            1 => s.login.as_str(),
                            2 if s.show => s.password.as_str(),
                            3 if s.show => s.again.as_str(),
                            _ => "",
                        };
                        let dots = match i {
                            2 if !s.show => s.password.chars().count(),
                            3 if !s.show => s.again.chars().count(),
                            _ => 0,
                        };
                        field(c, look, *b, on, raw, t(th_hint, en_hint), dots);
                        if *i == 2 || *i == 3 {
                            draw_eye(c, look, *b, s.show);
                        }
                    }
                    Ctl::Back => plain(c, look, *b, t("ย้อนกลับ", "Back")),
                    Ctl::Start => button(c, look, *b, t("ติดตั้ง", "Install"), s.person_problem().is_none()),
                    _ => {}
                }
            }
        }
        1 => {
            icon(c, look, "install", r.x + 22, r.y + 20, EMERALD);
            text(c, look, t("กำลังติดตั้ง…", "Installing…"), 20.0, r.x + 56, r.y + 40, TEXT, true);
            text(c, look, t("อย่าปิดเครื่องระหว่างนี้", "Do not turn the computer off meanwhile"), 13.0, r.x + 56, r.y + 64, DIM, false);
            let k = if s.fill > 0.0 { s.fill } else if s.total > 0 { s.done as f32 / s.total as f32 } else { 0.0 };
            let pct = format!("{}%", (k * 100.0).round() as i32);
            let pw = look.width(&pct, 34.0, true) as i32;
            text(c, look, &pct, 34.0, r.right() - 28 - pw, r.y + 132, EMERALD, true);
            let st = fit(look, &s.step, 15.0, false, (r.w - 90 - pw) as f32);
            text(c, look, &st, 15.0, r.x + 28, r.y + 128, TEXT, false);
            liquid_bar(c, look, Rect::new(r.x + 28, r.y + 150, r.w - 56, 26), k, s.phase);
            let n = if s.lang == 1 { format!("Step {} of {}", s.done, s.total) } else { format!("ขั้นที่ {} จาก {}", s.done, s.total) };
            text(c, look, &n, 13.0, r.x + 28, r.y + 204, DIM, false);
        }
        2 => {
            icon(c, look, "ok", r.x + 22, r.y + 20, EMERALD);
            text(c, look, t("ติดตั้งเสร็จแล้ว", "Installed"), 20.0, r.x + 56, r.y + 40, TEXT, true);
            text(c, look, t("เอาแผ่นออก แล้วเริ่มเครื่องใหม่", "Take the disc out and restart"), 15.0, r.x + 28, r.y + 110, TEXT, false);
            let then = if s.lang == 1 { format!("The computer will start {edition} from its disk") } else { format!("เครื่องจะเปิดเข้า {edition} จากดิสก์ได้เลย") };
            text(c, look, &then, 13.0, r.x + 28, r.y + 136, DIM, false);
            for (b, _) in &ctl {
                button(c, look, *b, t("เริ่มเครื่องใหม่", "Restart"), true);
            }
        }
        5 => {
            icon(c, look, "ok", r.x + 22, r.y + 20, EMERALD);
            let title = if s.lang == 1 { format!("{edition} is already installed here") } else { format!("{edition} ติดตั้งไว้แล้วในเครื่องนี้") };
            text(c, look, &title, 20.0, r.x + 56, r.y + 40, TEXT, true);
            let on = s.installed_on.clone().unwrap_or_default();
            let at = if s.lang == 1 { format!("On the disk {on}") } else { format!("อยู่บนดิสก์ {on}") };
            text(c, look, &at, 13.0, r.x + 56, r.y + 64, DIM, false);
            text(c, look, t("เอาแผ่นออก แล้วกดเริ่มเครื่องใหม่ เครื่องจะเปิดจากดิสก์", "Take the disc out and press Restart: the computer starts from its disk"), 15.0, r.x + 28, r.y + 120, TEXT, false);
            let over = fit(look, t("ถ้าตั้งใจติดตั้งใหม่ทับของเดิม กด ติดตั้งใหม่ทับ (ข้อมูลบนดิสก์จะหายหมด)", "To install again over it, press Install again (what is on the disk will be lost)"), 13.0, false, (r.w - 56) as f32);
            text(c, look, &over, 13.0, r.x + 28, r.y + 148, (251, 205, 120), false);
            for (b, k) in &ctl {
                match k {
                    Ctl::Reinstall => plain(c, look, *b, t("ติดตั้งใหม่ทับ", "Install again")),
                    _ => button(c, look, *b, t("เริ่มเครื่องใหม่", "Restart"), true),
                }
            }
        }
        _ => {
            icon(c, look, "error", r.x + 22, r.y + 20, (248, 113, 113));
            text(c, look, t("ติดตั้งไม่สำเร็จ", "The install did not finish"), 20.0, r.x + 56, r.y + 40, TEXT, true);
            text(c, look, t("ดิสก์ยังใช้ไม่ได้ ลองอีกครั้งได้เลย ตัวติดตั้งจะเริ่มใหม่ตั้งแต่ต้น", "The disk cannot be used yet. Try again: the installer starts from the beginning"), 13.0, r.x + 56, r.y + 64, DIM, false);
            let mut y = r.y + 110;
            for l in s.error.iter().rev().take(5).rev() {
                let f = fit(look, l, 12.0, false, (r.w - 56) as f32);
                text(c, look, &f, 12.0, r.x + 28, y, (250, 170, 160), false);
                y += 20;
            }
            for (b, _) in &ctl {
                button(c, look, *b, t("ลองอีกครั้ง", "Try again"), true);
            }
        }
    }
}

/// An icon on the desktop itself (the owner, 2026-12-02: "แสดง icon ที่หน้า desktop เลย").
pub struct DeskIcon {
    pub label: &'static str,
    pub icon: &'static str,
    pub cmd: &'static str,
}

/// Phai Server's desktop icons.
pub const SERVER_DESK_ICONS: [DeskIcon; 4] = [
    DeskIcon { label: "จัดการเซิร์ฟเวอร์", icon: "server", cmd: "server-manager" },
    DeskIcon { label: "ตั้งค่า", icon: "settings", cmd: "settings" },
    DeskIcon { label: "ไผ่มีอะไรให้", icon: "help", cmd: "about" },
    // the last, as on the Desktop: shown on the live CD only
    DeskIcon { label: "ติดตั้งลงเครื่อง", icon: "install", cmd: "setup" },
];

/// The desktop icons of this edition (the last is the installer, shown on the live CD).
pub fn desk_list() -> &'static [DeskIcon] {
    if server() {
        &SERVER_DESK_ICONS
    } else {
        &DESK_ICONS
    }
}

pub const DESK_ICONS: [DeskIcon; 5] = [
    DeskIcon { label: "ไผ่มีอะไรให้", icon: "mark", cmd: "about" },
    DeskIcon { label: "ไฟล์", icon: "files", cmd: "phai-files" },
    DeskIcon { label: "แอป Windows", icon: "window", cmd: "wine winefile" },
    DeskIcon { label: "ตั้งค่า", icon: "settings", cmd: "settings" },
    DeskIcon { label: "ติดตั้งลงเครื่อง", icon: "install", cmd: "setup" },
];

/// Where the desktop's icons are: a column on the left, under the menu bar. `live`: the CD
/// (only then the installer's icon).
pub fn desk_icons(w: i32, live: bool, px: i32) -> Vec<(Rect, usize)> {
    // none at the side any more (the owner, 2026-12-05: "ไม่ต้องเอาไว้ด้านข้างๆ"): every program is
    // in the program panel and the dock; the layout is kept for a desktop that asks for icons again
    if !DESK_ICONS_SHOWN {
        return vec![];
    }
    let n = if live { desk_list().len() } else { desk_list().len() - 1 };
    let _ = w;
    // on the left (the owner, 2026-12-02: "เอาไปชิดซ้ายสิ"); each cell grows with the icon
    let (cw, ch) = ((px + 64).max(92), px + 44);
    (0..n).map(|i| (Rect::new(8, menubar_h() + 18 + i as i32 * ch, cw, ch - 6), i)).collect()
}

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

fn draw_desk_icons(c: &mut Canvas, look: &mut Look, live: bool, pointer: (i32, i32), base: i32, springs: Option<&crate::spring::Springs>) {
    for (r, i) in desk_icons(c.logical().w, live, base) {
        let over = r.contains(pointer.0, pointer.1);
        // the water drop: up to 18 % bigger under the pointer, springing
        let k = springs.map(|s| s.get(&format!("desk{i}"))).unwrap_or(0.0);
        let px = (base as f32 * (1.0 + 0.36 * k)).round() as i32;
        // bare icons, no frame (the owner, 2026-12-02: "icon ไม่ต้องใส่กรอบมา"): a soft shadow
        // under them so they read on the grove, emerald when the pointer is on one
        let tile = Rect::new(r.x + (r.w - px) / 2, r.y + 8 - (px - base) / 2 - (k * 6.0) as i32, px, px);
        let d = &desk_list()[i];
        if !app_icon(c, look, d.icon, px, tile.x, tile.y, over) {
            let name = format!("{}-{px}", d.icon);
            if !look.icons.contains_key(&name) {
                if let Some(m) = crate::icon_mask(d.icon, px as usize) {
                    look.icons.insert(name.clone(), m);
                }
            }
            icon(c, look, &name, tile.x + 1, tile.y + 2, (0, 12, 6));
            icon(c, look, &name, tile.x, tile.y, if over { EMERALD } else { (232, 252, 240) });
        }
        let t = fit(look, d.label, 12.0, false, (r.w - 4) as f32);
        let tw = look.width(&t, 12.0, false) as i32;
        let (tx, ty) = (r.x + (r.w - tw) / 2, r.y + 8 + base + 17);
        text(c, look, &t, 12.0, tx + 1, ty + 1, (0, 10, 5), false);
        text(c, look, &t, 12.0, tx, ty, TEXT, false);
    }
}

/// What Phai gives, shown plainly (the owner, 2026-12-02: "เราต้องชู สิ่งที่เรามีและจัดให้").
pub const SHOWCASE_W: i32 = 760;
pub const SHOWCASE_H: i32 = 440;

const DESKTOP_GIVES: [(&str, &str); 7] = [
    ("web", "เว็บ เมล ไฟล์ ออฟฟิศ หนัง เพลง พร้อมใช้"),
    ("window", "รันโปรแกรม Windows ได้ ไม่ต้องมี Windows"),
    ("edit", "พิมพ์ไทยเกษมณีหรือปัตตะโชติ กด ~ สลับภาษา"),
    ("ok", "ตัวอักษรไทยถูกต้อง สระวรรณยุกต์ถูกที่"),
    ("install", "ติดตั้งจากแผ่นในราว 4 นาที ไม่ต้องต่อเน็ต"),
    ("memory", "จอของไผ่เอง วาดด้วย CPU ไม่ต้องมีการ์ดจอ"),
    ("office", "กำลังมา: กอไผ่ ชุดสำนักงานของไผ่"),
];

const SERVER_GIVES: [(&str, &str); 7] = [
    ("disk", "ติดตั้งจากแผ่นเดียว ไม่ต้องต่ออินเทอร์เน็ต"),
    ("memory", "เบา: ใช้หน่วยความจำราว 100 MB"),
    ("user", "ดูแลจากหน้าเว็บภาษาไทยหรือมือถือ"),
    ("key", "เข้าด้วย QR และ PIN ไม่ต้องจำรหัสยาว"),
    ("backup", "สำรองข้อมูลทุกคืน เก็บ 7 วัน กู้คืนได้"),
    ("update", "อัปเดตที่มีลายเซ็น ปลอดภัย ย้อนกลับได้"),
    ("network", "หาเครื่องในออฟฟิศเจอเอง ใช้ได้ทั้ง PC และบอร์ด ARM"),
];

fn draw_showcase(c: &mut Canvas, look: &mut Look, r: Rect) {
    icon(c, look, "mark", r.x + 24, r.y + 18, EMERALD);
    text(c, look, "ไผ่มีอะไรให้", 22.0, r.x + 64, r.y + 42, TEXT, true);
    text(c, look, "ฟรี ภาษาไทย ข้อมูลอยู่ในเครื่องของคุณ", 13.0, r.x + 64, r.y + 64, DIM, false);
    let col = (r.w - 60) / 2;
    for (k, (title, sub, items)) in [("Phai Desktop", "คอมพิวเตอร์สำหรับบ้าน โรงเรียน ออฟฟิศ", &DESKTOP_GIVES), ("Phai Server", "เครื่องแม่ข่ายประจำออฟฟิศ", &SERVER_GIVES)].iter().enumerate() {
        let x = r.x + 20 + k as i32 * (col + 20);
        let card = Rect::new(x, r.y + 86, col, r.h - 106);
        c.round(card, 12.0, |_, _, d| if d > -1.2 { rgba(150, 255, 200, 50) } else { rgba(52, 211, 153, 16) });
        text(c, look, title, 17.0, x + 18, card.y + 30, TEXT, true);
        text(c, look, sub, 12.0, x + 18, card.y + 50, DIM, false);
        for (n, (ic, line)) in items.iter().enumerate() {
            let y = card.y + 70 + n as i32 * 38;
            icon(c, look, &format!("{ic}-16"), x + 18, y + 4, EMERALD);
            let t = fit(look, line, 13.0, false, (col - 60) as f32);
            text(c, look, &t, 13.0, x + 44, y + 17, TEXT, false);
        }
    }
}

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
    /// The desktop icons' size (Ctrl + the wheel); default 40.
    pub icon_px: i32,
    /// The text size (`text_size = 16`), 11 to 24 pixels at 100 %; default 13 (TEXT_DEFAULT).
    pub text_px: i32,
    /// Windows pour into and out of their dock tile (the genie, 3 s) instead of fading where they
    /// stand (400 ms); default off (the owner, 2026-12-05: fading by default, the genie kept as a
    /// choice in ตั้งค่า: "เก็บไว้ ก็ได้ ... เสียดายทำไปแล้ว", "ตั้ง เป็น option ใน display").
    pub genie: bool,
    /// The screen's size chosen in ตั้งค่า (`screen = 1920x1080`); None: the screen's own best.
    pub screen: Option<(u16, u16)>,
    /// How large everything is drawn (`scale = 150` for 150 %); None: from the screen's own size
    /// ([`auto_scale`]).
    pub scale: Option<u16>,
    /// The screen's refresh chosen in แผงควบคุม (`refresh = 60`); None: the screen's highest (and 60
    /// while the battery saver is on). The owner, 2026-12-07: "สามารถลด refresh rate ได้ถ้าต้องการ".
    pub refresh: Option<u32>,
    /// The dock's programs by command (`dock = CMD`, one line each, in order); None: the edition's
    /// own. Pinned and unpinned from the right-click menu.
    pub dock: Option<Vec<String>>,
    /// The screen's size now, to light its button (not written).
    pub now: (u16, u16),
    /// Lines about the machine, filled when the window opens.
    pub machine: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { thai_layout: 0, language: 0, wine_wayland: true, icon_px: ICON_DEFAULT, text_px: TEXT_DEFAULT, genie: false, screen: None, scale: None, refresh: None, dock: None, now: (0, 0), machine: vec![] }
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
                // Phai's own word "pour", or the one the world knows, "genie" (the owner, 2026-12-05: both)
                ("windows", v) => s.genie = v == "pour" || v == "genie",
                ("screen", v) => s.screen = v.split_once('x').and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))),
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
                ("text_size", v) => s.text_px = v.parse::<i32>().ok().filter(|p| TEXT_SIZES.contains(p)).unwrap_or(TEXT_DEFAULT),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        let mut t = format!(
            "# Phai Desktop's settings, written by the settings window (ตั้งค่า)\nthai_layout = {}\nlanguage = {}\nwine_wayland = {}\ndesktop_icons = {}\nwindows = {}\n",
            if self.thai_layout == 1 { "pattachote" } else { "kedmanee" },
            if self.language == 1 { "en" } else { "th" },
            if self.wine_wayland { "yes" } else { "no" },
            self.icon_px,
            if self.genie { "pour" } else { "fade" }
        );
        if let Some((w, h)) = self.screen {
            t.push_str(&format!("screen = {w}x{h}\n"));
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
        if let Some(d) = &self.dock {
            // ไผ่ first, so an empty dock (ไผ่ alone) is still written
            t.push_str("dock = programs\n");
            for c in d.iter().filter(|c| c.as_str() != "programs" && !c.contains('\n')) {
                t.push_str(&format!("dock = {c}\n"));
            }
        }
        t
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Set {
    Layout(u8),
    WineWayland,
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

pub const SETTINGS_W: i32 = 560;
pub const SETTINGS_H: i32 = 496;

pub fn settings_controls(r: Rect) -> Vec<(Rect, Set)> {
    vec![
        (Rect::new(r.x + 220, r.y + 92, 130, 32), Set::Layout(0)),
        (Rect::new(r.x + 356, r.y + 92, 150, 32), Set::Layout(1)),
        (Rect::new(r.x + 220, r.y + 192, 286, 32), Set::WineWayland),
        (Rect::new(r.x + 220, r.y + 288, 130, 32), Set::Windows(false)),
        (Rect::new(r.x + 356, r.y + 288, 150, 32), Set::Windows(true)),
        (Rect::new(r.x + 220, r.y + 336, 92, 32), Set::Screen(SCREEN_SIZES[0].0, SCREEN_SIZES[0].1)),
        (Rect::new(r.x + 317, r.y + 336, 92, 32), Set::Screen(SCREEN_SIZES[1].0, SCREEN_SIZES[1].1)),
        (Rect::new(r.x + 414, r.y + 336, 92, 32), Set::Screen(SCREEN_SIZES[2].0, SCREEN_SIZES[2].1)),
        (Rect::new(r.right() - 200, r.bottom() - 54, 180, 34), Set::Defaults),
        (Rect::new(r.x + 28, r.bottom() - 54, 200, 34), Set::Users),
    ]
}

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

fn draw_settings(c: &mut Canvas, look: &mut Look, r: Rect, s: &Settings) {
    icon(c, look, "settings", r.x + 22, r.y + 20, EMERALD);
    text(c, look, "ตั้งค่า", 20.0, r.x + 56, r.y + 40, TEXT, true);
    text(c, look, "ทุกอย่างตั้งไว้ให้ใช้ได้เลย เปลี่ยนได้ที่นี่", 13.0, r.x + 56, r.y + 62, DIM, false);
    let rows: [(&str, i32); 6] = [("แป้นพิมพ์ภาษาไทย", 112), ("สลับภาษา", 160), ("โปรแกรม Windows", 212), ("เวลา", 260), ("หน้าต่างเปิดปิด", 308), ("ขนาดจอ", 356)];
    for (label, y) in rows {
        text(c, look, label, 14.0, r.x + 28, r.y + y + 1, TEXT, true);
    }
    text(c, look, "กดปุ่ม ~ (ซ้ายของเลข 1) หรือคลิก ไทย/EN บนแถบเมนู", 13.0, r.x + 220, r.y + 161, DIM, false);
    text(c, look, "เวลาประเทศไทย (UTC+7) ปีพุทธศักราช", 13.0, r.x + 220, r.y + 261, DIM, false);
    for m in s.machine.iter().take(2).enumerate() {
        text(c, look, m.1, 12.0, r.x + 28, r.y + 396 + m.0 as i32 * 20, (110, 165, 138), false);
    }
    for (b, k) in settings_controls(r) {
        let (label, on) = match k {
            Set::Layout(0) => ("เกษมณี", s.thai_layout == 0),
            Set::Layout(_) => ("ปัตตะโชติ", s.thai_layout == 1),
            Set::WineWayland => (if s.wine_wayland { "ใช้จอของไผ่ · เปิดอยู่" } else { "ใช้จอของไผ่ · ปิดอยู่" }, s.wine_wayland),
            Set::Defaults => ("คืนค่าเริ่มต้น", false),
            Set::Users => ("ผู้ใช้ของเครื่อง", false),
            Set::Windows(false) => ("ค่อยๆ จาง", !s.genie),
            Set::Windows(true) => ("ไหลเข้า dock", s.genie),
            Set::Screen(w, h) => (["1280×800", "1600×900", "1920×1080"][SCREEN_SIZES.iter().position(|z| *z == (w, h)).unwrap_or(0)], s.now == (w, h)),
        };
        // a choice, as a form's buttons of class `choice`: the one chosen is emerald water
        drop_at(c, look, b, on, true);
        let lw = look.width(label, 13.5, false) as i32;
        text(c, look, label, 13.5, b.x + (b.w - lw) / 2, b.y + (b.h as f32 / 2.0 + 13.5 * 0.42).round() as i32, if on { TEXT } else { DIM }, false);
    }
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

/// The right-click menu's box and rows (the owner, 2026-12-05: "คลิกขวา ก็แสดง dialog"), opened
/// at `at`: narrow and plain ("ทำอะไรให้เล็กๆ ดูมินิมอล"), kept on the screen.
pub fn ctx_layout(at: (i32, i32), rows: usize, w: i32, h: i32) -> (Rect, Vec<Rect>) {
    let (rw, rh, pad) = (tx(200), tx(28), 5);
    let bh = rows as i32 * rh + 2 * pad;
    let x = at.0.min(w - rw - 4).max(4);
    let y = if at.1 + bh > h - 4 { (at.1 - bh).max(menubar_h()) } else { at.1 };
    let r = Rect::new(x, y, rw, bh);
    (r, (0..rows as i32).map(|k| Rect::new(x + pad, y + pad + k * rh, rw - 2 * pad, rh)).collect())
}

fn draw_ctx(c: &mut Canvas, look: &mut Look, rows: &[(String, &'static str, bool)], at: (i32, i32), pointer: (i32, i32)) {
    // Look 2, as the Phai menu: square, the bar's frost, its edges the bar's line, a see-through
    // bar under the pointer edge to edge
    let (r, places) = ctx_layout(at, rows.len(), c.logical().w, c.logical().h);
    c.shadow(r, 0.0, 22.0, 10, 0.55);
    c.frost(r, &look.frosted, 0.55);
    for e in [Rect::new(r.x, r.y, r.w, 1), Rect::new(r.x, r.bottom() - 1, r.w, 1), Rect::new(r.x, r.y, 1, r.h), Rect::new(r.right() - 1, r.y, 1, r.h)] {
        c.fill(e, EDGE);
    }
    for ((words, ic, on), p) in rows.iter().zip(places) {
        if *on && p.contains(pointer.0, pointer.1) {
            c.fill(Rect::new(r.x + 1, p.y, r.w - 2, p.h), rgba(52, 211, 153, 80));
        }
        let col = if *on { TEXT } else { DIM };
        if !ic.is_empty() {
            icon(c, look, &format!("{ic}-16"), p.x + 8, p.y + (p.h - 16) / 2, if *on { EMERALD } else { DIM });
        }
        let t = fit(look, words, 12.0, false, (p.w - 40) as f32);
        text(c, look, &t, 12.0, p.x + 32, p.y + p.h * 2 / 3, col, false);
    }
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

/// การตั้งค่าด่วน (crate::quick): six switches, brightness and sound, the battery, แผงควบคุม and power;
/// a switch the machine lacks is dimmed with the reason under its name.
fn quick_panel(c: &mut Canvas, look: &mut Look, q: &crate::quick::Quick, pointer: (i32, i32)) {
    use crate::quick::{layout, TILES};
    let l = layout(c.logical().w, menubar_h());
    let r = l.panel;
    c.shadow(r, 14.0, 22.0, 8, 0.55);
    // Look 2: the bar's even frost, a little darker for the words, its rim the bar's line
    c.frost_round(r, 14.0, &look.frosted, 0.62);
    c.round(r, 14.0, |_, _, d| if d > -1.0 { EDGE } else { rgba(6, 20, 13, 90) });
    for (k, t) in TILES.iter().enumerate() {
        let tr = l.tiles[k];
        let (on, can, more) = q.state(*t);
        let over = can && tr.contains(pointer.0, pointer.1);
        let fill = match (on, over) {
            (true, false) => rgba(16, 150, 100, 235),
            (true, true) => rgba(24, 170, 115, 245),
            (false, true) => rgba(255, 255, 255, 34),
            (false, false) => rgba(255, 255, 255, 20),
        };
        c.round(tr, 10.0, |_, _, _| fill);
        let (ic, name) = t.look();
        let ic = if *t == crate::quick::Tile::Lang && !q.thai { "lang-en" } else { ic };
        let col = if !can { (110, 150, 128) } else if on { (240, 255, 248) } else { TEXT };
        icon(c, look, ic, tr.x + 10, tr.y + 9, col);
        let n = fit(look, name, 12.0, true, (tr.w - 20) as f32);
        text(c, look, &n, 12.0, tr.x + 10, tr.y + tr.h * 48 / 68, if can { TEXT } else { (130, 170, 148) }, true);
        let m = fit(look, &more, 10.5, false, (tr.w - 20) as f32);
        text(c, look, &m, 10.5, tr.x + 10, tr.y + tr.h * 62 / 68, if on { (210, 255, 232) } else { DIM }, false);
        if t.has_more() && can {
            icon(c, look, "forward-16", tr.right() - 24, tr.y + 12, if on { (240, 255, 248) } else { DIM });
        }
    }
    let slider = |c: &mut Canvas, look: &mut Look, (row, bar): (Rect, Rect), name: &str, v: Option<f32>, note: &str| {
        icon(c, look, name, row.x, row.y + (row.h - 24) / 2, if v.is_some() { TEXT } else { (110, 150, 128) });
        match v {
            Some(v) => {
                c.round(bar, 3.0, |_, _, _| rgba(255, 255, 255, 40));
                let fill = Rect::new(bar.x, bar.y, (bar.w as f32 * v) as i32, bar.h);
                c.round(fill, 3.0, |_, _, _| rgba(52, 211, 153, 255));
                let k = Rect::new(fill.right() - 9, bar.y - 6, 18, 18);
                c.shadow(k, 9.0, 4.0, 1, 0.5);
                c.round(k, 9.0, |_, _, _| rgba(232, 255, 243, 255));
            }
            None => {
                text(c, look, note, 11.5, bar.x, row.y + row.h * 2 / 3, (130, 170, 148), false);
            }
        }
    };
    slider(c, look, l.bright, "brightness", q.brightness, "จอนี้ปรับความสว่างจากเครื่องไม่ได้");
    let vol = q.volume.map(|(v, m)| if m { 0.0 } else { v as f32 / 100.0 });
    slider(c, look, l.sound, if q.volume.is_some_and(|v| v.1) { "mute" } else { "sound" }, vol, "ไม่มีเสียงออก");
    c.round(l.foot, 13.0, |_, _, _| rgba(0, 0, 0, 70));
    if !q.battery.is_empty() {
        icon(c, look, "battery-charge", l.foot.x + 18, l.foot.y + (l.foot.h - 24) / 2, EMERALD);
        text(c, look, &q.battery, 12.0, l.foot.x + 50, l.foot.y + l.foot.h * 3 / 5, TEXT, false);
    }
    for (b, ic) in [(l.settings, "settings"), (l.power, "power")] {
        let over = b.contains(pointer.0, pointer.1);
        c.round(b, 18.0, |_, _, _| rgba(255, 255, 255, if over { 50 } else { 26 }));
        icon(c, look, ic, b.x + 6, b.y + 6, TEXT);
    }
}

/// Alt+Tab (desktop/docs/windows-like.md): the windows as pictures in a row in the middle of the
/// screen, the one chosen outlined in emerald, each one's icon and title under it; as many as fit,
/// the row moving so the chosen one is always there.
pub fn switcher(c: &mut Canvas, look: &mut Look, cards: &[(&[u32], usize, usize, &str, &str)], chosen: usize) {
    let l = c.logical();
    let (cw, ch, gap) = (220, 150, 18);
    let room = (((l.w - 80 + gap) / (cw + gap)) as usize).clamp(1, 8);
    let n = cards.len().min(room);
    let first = if chosen < n { 0 } else { chosen + 1 - n };
    let ni = n as i32;
    let width = ni * cw + (ni - 1) * gap + 48;
    let r = Rect::new((l.w - width) / 2, (l.h - ch - 96) / 2, width, ch + 96);
    c.shadow(r, 18.0, 22.0, 8, 0.55);
    // Look 2: the bar's even frost, a little darker for the words, its rim the bar's line
    c.frost_round(r, 18.0, &look.frosted, 0.62);
    c.round(r, 18.0, |_, _, d| if d > -1.0 { EDGE } else { rgba(6, 20, 13, 90) });
    for (slot_k, (k, &(px, pw, ph, title, ic))) in cards.iter().enumerate().skip(first).take(n).enumerate() {
        let slot = Rect::new(r.x + 24 + slot_k as i32 * (cw + gap), r.y + 24, cw, ch);
        let on = k == chosen;
        if on {
            c.round(slot.grow(6), 12.0, |_, _, _| rgba(52, 211, 153, 60));
            c.round(slot.grow(6), 12.0, |_, _, d| if d > -2.5 { rgba(52, 211, 153, 255) } else { 0 });
        }
        if pw > 0 && ph > 0 && px.len() >= pw * ph {
            let k2 = (slot.w as f32 / pw as f32).min(slot.h as f32 / ph as f32);
            let (dw, dh) = ((pw as f32 * k2) as i32, (ph as f32 * k2) as i32);
            c.picture_scaled(px, pw, ph, Rect::new(slot.x + (slot.w - dw) / 2, slot.y + (slot.h - dh) / 2, dw, dh), 1.0);
        } else {
            // no picture (minimized before it was seen): its program's icon, large
            c.round(slot, 8.0, |_, _, _| rgba(255, 255, 255, 14));
            if !app_icon(c, look, ic, 64, slot.x + (slot.w - 64) / 2, slot.y + (slot.h - 64) / 2, false) {
                icon(c, look, "window-40", slot.x + (slot.w - 40) / 2, slot.y + (slot.h - 40) / 2, DIM);
            }
        }
        if !app_icon(c, look, ic, 18, slot.x + 2, slot.bottom() + 12, false) {
            icon(c, look, "window-16", slot.x + 3, slot.bottom() + 13, if on { EMERALD } else { DIM });
        }
        let t = fit(look, title, 12.0, on, (slot.w - 28) as f32);
        text(c, look, &t, 12.0, slot.x + 26, slot.bottom() + 25, if on { TEXT } else { DIM }, on);
    }
}

/// The Phai menu (the bamboo at the top left), as the Apple menu (the owner, 2026-12-06: "คลิก menu
/// ซ้ายบน ใน macos มีอะไร?", then "จัดมา"); the program panel stays on the Win key and the dock's
/// bamboo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaiItem {
    About,
    Settings,
    Center,
    Recent,
    ForceQuit,
    Sleep,
    Restart,
    Shutdown,
    Lock,
    Logout,
}

/// The rows: the item, its words, its icon, its keys (None: a line between groups).
pub const PHAI_MENU: [Option<(PhaiItem, &str, &str, &str)>; 15] = [
    Some((PhaiItem::About, "เกี่ยวกับเครื่องนี้", "help", "")),
    None,
    Some((PhaiItem::Settings, "แผงควบคุม", "settings", "Win+I")),
    Some((PhaiItem::Center, "ศูนย์โปรแกรม", "install", "")),
    None,
    Some((PhaiItem::Recent, "รายการล่าสุด", "clock", "")),
    None,
    Some((PhaiItem::ForceQuit, "บังคับปิดโปรแกรม", "close", "Ctrl+Alt+Esc")),
    None,
    Some((PhaiItem::Sleep, "พักเครื่อง", "night", "")),
    Some((PhaiItem::Restart, "เริ่มใหม่", "restart", "")),
    Some((PhaiItem::Shutdown, "ปิดเครื่อง", "power", "")),
    None,
    Some((PhaiItem::Lock, "ล็อกหน้าจอ", "key", "Win+L")),
    Some((PhaiItem::Logout, "ออกจากระบบ", "user", "")),
];

const PM_LINE: i32 = 9;

fn pm_row() -> i32 {
    tx(34)
}

pub fn pm_w() -> i32 {
    tx(320)
}

/// Each row's tile colour (Look 2: an icon on a tile of its colour).
fn pm_tile(it: PhaiItem) -> (u8, u8, u8) {
    match it {
        PhaiItem::About => (100, 116, 139),
        PhaiItem::Settings => (71, 85, 105),
        PhaiItem::Center => (16, 185, 129),
        PhaiItem::Recent => (219, 39, 119),
        PhaiItem::ForceQuit | PhaiItem::Shutdown => (220, 38, 38),
        PhaiItem::Sleep => (79, 70, 229),
        PhaiItem::Restart => (37, 99, 235),
        PhaiItem::Lock => (234, 88, 12),
        PhaiItem::Logout => (100, 116, 139),
    }
}

/// The Phai menu's panel and its rows' places: hanging from the bamboo's place on the menu bar, no
/// gap, square (Look 2, desktop/docs/look2.md; the owner: "เหลี่ยมๆ ออกมาจาก menu เลย ให้ชิดติดกันกับ
/// menu เลย"); a row is the panel's whole width.
pub fn phai_menu() -> (Rect, Vec<(Rect, PhaiItem)>) {
    let x = menubar(0).start.x;
    let top = menubar_h();
    let mut y = top + 4;
    let mut rows = vec![];
    for r in PHAI_MENU.iter() {
        match r {
            Some((it, ..)) => {
                rows.push((Rect::new(x + 1, y, pm_w() - 2, pm_row()), *it));
                y += pm_row();
            }
            None => y += PM_LINE,
        }
    }
    (Rect::new(x, top, pm_w(), y + 4 - top), rows)
}

/// รายการล่าสุด's own menu, against the panel's right edge at its row: `n` programs (at least one row,
/// for "nothing yet").
pub fn recent_menu(n: usize) -> (Rect, Vec<Rect>) {
    let (panel, rows) = phai_menu();
    let at = rows.iter().find(|(_, it)| *it == PhaiItem::Recent).map(|(r, _)| *r).unwrap_or(panel);
    let n = n.max(1) as i32;
    let r = Rect::new(panel.right() - 1, at.y - 4, tx(250), n * pm_row() + 8);
    (r, (0..n).map(|k| Rect::new(r.x + 1, r.y + 4 + k * pm_row(), r.w - 2, pm_row())).collect())
}

/// Whether รายการล่าสุด's own menu shows: the pointer on its row or in it.
pub fn recent_open(pointer: (i32, i32), n: usize) -> bool {
    let (_, rows) = phai_menu();
    let on_row = rows.iter().any(|(r, it)| *it == PhaiItem::Recent && r.contains(pointer.0, pointer.1));
    on_row || recent_menu(n).0.contains(pointer.0, pointer.1)
}

/// A sheet of the menu bar's own frost with the bar's line round it (left, right, bottom; the top
/// is the bar's).
fn sheet(c: &mut Canvas, look: &mut Look, r: Rect) {
    c.shadow(r, 0.0, 22.0, 10, 0.55);
    c.frost(r, &look.frosted, 0.55);
    for e in [Rect::new(r.x, r.y, 1, r.h), Rect::new(r.right() - 1, r.y, 1, r.h), Rect::new(r.x, r.bottom() - 1, r.w, 1)] {
        c.fill(e, EDGE);
    }
}

/// An icon on a rounded tile of its colour, lighter at the top.
fn tile_icon(c: &mut Canvas, look: &mut Look, r: Rect, ic: &str, col: (u8, u8, u8)) {
    let top = (col.0.saturating_add(40), col.1.saturating_add(40), col.2.saturating_add(40));
    c.round_at(r, r.w as f32 * 0.28, |_, y, _| {
        let t = ((y - r.y as f32) / r.h.max(1) as f32).clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
        rgba(m(top.0, col.0), m(top.1, col.1), m(top.2, col.2), 255)
    });
    icon(c, look, &format!("{ic}-16"), r.x + (r.w - 16) / 2, r.y + (r.h - 16) / 2, (255, 255, 255));
}

fn draw_phai_menu(c: &mut Canvas, look: &mut Look, person: &str, recent: &[&str], pointer: (i32, i32)) {
    let (panel, rows) = phai_menu();
    // the bamboo's place on the bar and the menu: one sheet, no line between them
    let start = menubar(c.logical().w).start;
    let tab = Rect::new(start.x, 0, start.w, menubar_h());
    c.frost(tab, &look.frosted, 0.55);
    icon(c, look, "mark-18", start.x + 6, (menubar_h() - 18) / 2, EMERALD);
    text(c, look, "ไผ่", 13.0, start.x + 28, mb_base(), TEXT, false);
    sheet(c, look, panel);
    c.frost(Rect::new(start.x + 1, menubar_h() - 1, start.w - 2, 1), &look.frosted, 0.55);
    c.fill(Rect::new(start.x, 0, 1, menubar_h()), EDGE);
    c.fill(Rect::new(start.right() - 1, 0, 1, menubar_h()), EDGE);
    // the lines between groups
    let mut y = menubar_h() + 4;
    for r in PHAI_MENU.iter() {
        match r {
            Some(_) => y += pm_row(),
            None => {
                c.fill(Rect::new(panel.x + 12, y + PM_LINE / 2, panel.w - 24, 1), EDGE);
                y += PM_LINE;
            }
        }
    }
    let sub = recent_open(pointer, recent.len());
    for (r, it) in &rows {
        let (_, words, ic, keys) = PHAI_MENU.iter().flatten().find(|(i, ..)| i == it).copied().unwrap();
        // the row under the pointer: a see-through bar, edge to edge
        let lit = r.contains(pointer.0, pointer.1) || (*it == PhaiItem::Recent && sub);
        if lit {
            c.fill(*r, rgba(52, 211, 153, 80));
        }
        let t = tx(22);
        tile_icon(c, look, Rect::new(r.x + 11, r.y + (r.h - t) / 2, t, t), ic, pm_tile(*it));
        let base = r.y + r.h * 2 / 3;
        let words = if *it == PhaiItem::Logout && !person.is_empty() { format!("ออกจากระบบ {person}…") } else { words.to_string() };
        // the keys as small caps from the right
        let caps: Vec<&str> = if keys.is_empty() { vec![] } else { keys.split('+').collect() };
        let caps_w: i32 = caps.iter().map(|k| look.width(k, 10.5, false) as i32 + 16).sum();
        let tw = fit(look, &words, 12.5, false, (r.w - 56 - caps_w) as f32);
        text(c, look, &tw, 12.5, r.x + 11 + t + 11, base, if lit { (255, 255, 255) } else { TEXT }, false);
        if *it == PhaiItem::Recent {
            icon(c, look, "forward-16", r.right() - 26, r.y + (r.h - 16) / 2, if lit { (255, 255, 255) } else { DIM });
        } else {
            let mut x = r.right() - 10;
            for k in caps.iter().rev() {
                let w = look.width(k, 10.5, false) as i32 + 12;
                x -= w;
                let cap = Rect::new(x, r.y + (r.h - tx(18)) / 2, w, tx(18));
                c.fill(cap, rgba(255, 255, 255, if lit { 60 } else { 22 }));
                text(c, look, k, 10.5, cap.x + 6, cap.y + cap.h * 3 / 4, if lit { (255, 255, 255) } else { DIM }, false);
                x -= 4;
            }
        }
    }
    if sub {
        let (m, places) = recent_menu(recent.len());
        sheet(c, look, m);
        c.fill(Rect::new(m.x, m.y, m.w, 1), EDGE);
        if recent.is_empty() {
            text(c, look, "ยังไม่ได้เปิดโปรแกรมใด", 12.0, places[0].x + 12, places[0].y + places[0].h * 2 / 3, DIM, false);
        }
        for (r, name) in places.iter().zip(recent) {
            let lit = r.contains(pointer.0, pointer.1);
            if lit {
                c.fill(*r, rgba(52, 211, 153, 80));
            }
            let t = fit(look, name, 12.5, false, (r.w - 24) as f32);
            text(c, look, &t, 12.5, r.x + 12, r.y + r.h * 2 / 3, if lit { (255, 255, 255) } else { TEXT }, false);
        }
    }
}

/// A place on the screen for a window, in twelfths of the work area (x, y, w, h): the area between
/// the menu bar and the dock's top, as maximized windows have (desktop/docs/windows-like.md, Snap).
pub type Zone = (i32, i32, i32, i32);

/// The layouts offered on the green light: halves, two thirds and a third, three columns, quarters.
pub const LAYOUTS: [&[Zone]; 4] = [
    &[(0, 0, 6, 12), (6, 0, 6, 12)],
    &[(0, 0, 8, 12), (8, 0, 4, 12)],
    &[(0, 0, 4, 12), (4, 0, 4, 12), (8, 0, 4, 12)],
    &[(0, 0, 6, 6), (6, 0, 6, 6), (0, 6, 6, 6), (6, 6, 6, 6)],
];

/// The whole place of a zone on a `w` x `h` screen, title bar included.
pub fn zone_outer(w: i32, h: i32, z: Zone) -> Rect {
    let m = maximized(w, h);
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
    let m = maximized(w, h);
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

/// The green light's menu for a window with content `win` on a screen `sw` wide: its panel and
/// each layout's zones (the layout, the zone, where it is drawn).
pub fn snap_menu(win: Rect, sw: i32) -> (Rect, Vec<(usize, usize, Rect)>) {
    let light = button(win, 1);
    let (mw, mh, gap) = (84, 54, 10);
    let (rw, rh) = (4 * mw + 3 * gap + 24, 2 * mh + gap + 24 + 26);
    let r = Rect::new((light.x + light.w / 2 - rw / 2).clamp(8, (sw - rw - 8).max(8)), light.bottom() + 10, rw, rh);
    let mut zones = vec![];
    for (k, layout) in LAYOUTS.iter().enumerate() {
        let m = Rect::new(r.x + 12 + k as i32 * (mw + gap), r.y + 34, mw, mh * 2 + gap);
        for (z, &(x, y, w, h)) in layout.iter().enumerate() {
            zones.push((k, z, Rect::new(m.x + x * m.w / 12 + 2, m.y + y * m.h / 12 + 2, w * m.w / 12 - 4, h * m.h / 12 - 4)));
        }
    }
    (r, zones)
}

/// The green light's menu drawn, the zone under the pointer lit.
fn draw_snap_menu(c: &mut Canvas, look: &mut Look, win: Rect, pointer: (i32, i32)) {
    let (r, zones) = snap_menu(win, c.logical().w);
    c.shadow(r, 12.0, 22.0, 8, 0.55);
    // Look 2: the bar's even frost, a little darker for the words, its rim the bar's line
    c.frost_round(r, 12.0, &look.frosted, 0.62);
    c.round(r, 12.0, |_, _, d| if d > -1.0 { EDGE } else { rgba(6, 20, 13, 90) });
    text(c, look, "จัดหน้าต่าง", 11.5, r.x + 14, r.y + 22, DIM, false);
    for (_, _, zr) in zones {
        let on = zr.contains(pointer.0, pointer.1);
        c.round(zr, 5.0, |_, _, _| if on { rgba(52, 211, 153, 255) } else { rgba(255, 255, 255, 34) });
    }
}

/// A window being dragged to an edge: where it will go, as lit glass.
fn draw_snap_target(c: &mut Canvas, look: &mut Look, z: Zone) {
    let l = c.logical();
    let o = zone_outer(l.w, l.h, z);
    let r = Rect::new(o.x + 6, o.y + 6, o.w - 12, o.h - 12);
    c.glass(r, 12.0, &look.frosted, 0.2, 0.3);
    c.round(r, 12.0, |_, _, d| if d > -2.0 { rgba(52, 211, 153, 220) } else { rgba(52, 211, 153, 40) });
}

/// Drafts of a newer look (the owner, 2026-12-06: "control panel ดูแล้วมันล้าสมัยมากๆ และเมนู หรืออะไร
/// หลายๆ อย่าง ดูมันล้าสมัย ทำให้มันล้ำๆ หน่อยสิ"), drawn for the owner to see before anything is
/// made: แผงควบคุม as a modern settings window (coloured icon tiles in the side bar, the page in
/// rounded groups of rows, switches, sliders and segmented choices), and the menus.
pub mod look2 {
    use super::*;

    /// A colour for each kind of setting, as the icon tiles of a phone's or a Mac's settings.
    pub const TILE: [(&str, (u8, u8, u8)); 9] = [
        ("menu", (100, 116, 139)),
        ("settings", (71, 85, 105)),
        ("wifi", (37, 99, 235)),
        ("window", (124, 58, 237)),
        ("install", (16, 185, 129)),
        ("user", (234, 88, 12)),
        ("clock", (219, 39, 119)),
        ("office", (14, 116, 144)),
        ("update", (5, 150, 105)),
    ];

    /// An icon on a rounded square of its colour.
    pub fn tile(c: &mut Canvas, look: &mut Look, r: Rect, ic: &str, col: (u8, u8, u8)) {
        let top = (col.0.saturating_add(40), col.1.saturating_add(40), col.2.saturating_add(40));
        c.round_at(r, r.w as f32 * 0.28, |_, y, _| {
            let t = ((y - r.y as f32) / r.h.max(1) as f32).clamp(0.0, 1.0);
            let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
            rgba(m(top.0, col.0), m(top.1, col.1), m(top.2, col.2), 255)
        });
        let name = if r.w >= 28 { ic.to_string() } else { format!("{ic}-16") };
        let isz = if r.w >= 28 { 24 } else { 16 };
        icon(c, look, &name, r.x + (r.w - isz) / 2, r.y + (r.h - isz) / 2, (255, 255, 255));
    }

    /// A switch, on (emerald, the knob right) or off.
    pub fn switch(c: &mut Canvas, r: Rect, on: bool) {
        c.round(r, r.h as f32 / 2.0, |_, _, _| if on { rgba(16, 185, 129, 255) } else { rgba(255, 255, 255, 46) });
        let d = r.h - 4;
        let k = Rect::new(if on { r.right() - d - 2 } else { r.x + 2 }, r.y + 2, d, d);
        c.shadow(k, d as f32 / 2.0, 3.0, 1, 0.4);
        c.round(k, d as f32 / 2.0, |_, _, _| rgba(250, 255, 252, 255));
    }

    /// A slider 0..1 with an icon at each end.
    pub fn slider(c: &mut Canvas, look: &mut Look, r: Rect, v: f32, left: &str, right: &str) {
        icon(c, look, &format!("{left}-16"), r.x, r.y + (r.h - 16) / 2, DIM);
        icon(c, look, right, r.right() - 24, r.y + (r.h - 24) / 2, DIM);
        let bar = Rect::new(r.x + 26, r.y + r.h / 2 - 3, r.w - 26 - 32, 6);
        c.round(bar, 3.0, |_, _, _| rgba(255, 255, 255, 34));
        let fill = Rect::new(bar.x, bar.y, (bar.w as f32 * v) as i32, bar.h);
        c.round(fill, 3.0, |_, _, _| rgba(52, 211, 153, 255));
        let k = Rect::new(fill.right() - 10, bar.y - 7, 20, 20);
        c.shadow(k, 10.0, 5.0, 2, 0.5);
        c.round(k, 10.0, |_, _, _| rgba(250, 255, 252, 255));
    }

    /// Choices side by side in one pill, the chosen one lit.
    pub fn segmented(c: &mut Canvas, look: &mut Look, r: Rect, items: &[&str], chosen: usize) {
        c.round(r, r.h as f32 / 2.0, |_, _, _| rgba(0, 0, 0, 70));
        let w = (r.w - 4) / items.len() as i32;
        for (k, t) in items.iter().enumerate() {
            let s = Rect::new(r.x + 2 + k as i32 * w, r.y + 2, w, r.h - 4);
            if k == chosen {
                c.shadow(s, s.h as f32 / 2.0, 4.0, 1, 0.35);
                c.round(s, s.h as f32 / 2.0, |_, _, _| rgba(52, 211, 153, 235));
            }
            let tw = look.width(t, 12.0, k == chosen) as i32;
            text(c, look, t, 12.0, s.x + (s.w - tw) / 2, s.y + s.h * 2 / 3 + 1, if k == chosen { (4, 40, 28) } else { TEXT }, k == chosen);
        }
    }

    /// A drop-down as a soft chip with a chevron.
    pub fn chip(c: &mut Canvas, look: &mut Look, r: Rect, t: &str) {
        c.round(r, 8.0, |_, _, _| rgba(255, 255, 255, 26));
        text(c, look, t, 12.5, r.x + 12, r.y + r.h * 2 / 3, TEXT, false);
        icon(c, look, "forward-16", r.right() - 24, r.y + (r.h - 16) / 2, DIM);
    }

    /// A group of rows: a rounded card, a hairline between rows.
    pub fn group(c: &mut Canvas, r: Rect, rows: i32, row_h: i32) {
        c.round(r, 12.0, |_, _, _| rgba(255, 255, 255, 16));
        c.round(r, 12.0, |_, _, d| if d > -1.0 { rgba(150, 255, 200, 30) } else { 0 });
        for k in 1..rows {
            c.fill(Rect::new(r.x + 56, r.y + k * row_h, r.w - 56 - 16, 1), rgba(150, 255, 200, 22));
        }
    }

    /// A row's icon tile, title and second line.
    pub fn row(c: &mut Canvas, look: &mut Look, r: Rect, ic: &str, col: (u8, u8, u8), title: &str, more: &str) {
        tile(c, look, Rect::new(r.x + 14, r.y + (r.h - 28) / 2, 28, 28), ic, col);
        if more.is_empty() {
            text(c, look, title, 13.0, r.x + 56, r.y + r.h / 2 + 5, TEXT, false);
        } else {
            text(c, look, title, 13.0, r.x + 56, r.y + r.h / 2 - 2, TEXT, false);
            text(c, look, more, 11.0, r.x + 56, r.y + r.h / 2 + 14, DIM, false);
        }
    }

    /// แผงควบคุม, the system page, in the newer look, inside `win` (its whole window).
    pub fn settings(c: &mut Canvas, look: &mut Look, win: Rect, pointer: (i32, i32)) {
        // the window: one sheet of frosted glass, rounder, a soft rim
        c.shadow(win, 16.0, 40.0, 14, 0.6);
        c.glass(win, 16.0, &look.frosted, 0.66, 0.14);
        c.round(win, 16.0, |_, _, d| if d > -1.0 { rgba(170, 255, 215, 60) } else { 0 });
        // the side bar: a little lighter, the lights at its top
        let side = Rect::new(win.x + 1, win.y + 1, 250, win.h - 2);
        c.round(side, 15.0, |_, _, _| rgba(255, 255, 255, 10));
        for (k, col) in [(255, 95, 87), (254, 188, 46), (40, 200, 64)].iter().enumerate() {
            let d = Rect::new(win.x + 18 + k as i32 * 20, win.y + 18, 12, 12);
            c.round(d, 6.0, |_, _, _| rgba(col.0, col.1, col.2, 255));
        }
        let search = Rect::new(side.x + 14, win.y + 46, side.w - 28, 32);
        c.round(search, 9.0, |_, _, _| rgba(0, 0, 0, 60));
        icon(c, look, "search-16", search.x + 10, search.y + 8, DIM);
        text(c, look, "ค้นหา", 12.5, search.x + 32, search.y + 21, (120, 160, 140), false);
        // the person, as a card with a round picture
        let me = Rect::new(side.x + 10, search.bottom() + 12, side.w - 20, 56);
        c.round(me, 10.0, |_, _, _| rgba(255, 255, 255, 14));
        let av = Rect::new(me.x + 10, me.y + 9, 38, 38);
        c.round_at(av, 19.0, |_, y, _| {
            let t = ((y - av.y as f32) / av.h as f32).clamp(0.0, 1.0);
            rgba((52.0 - 30.0 * t) as u8, (211.0 - 60.0 * t) as u8, (153.0 - 40.0 * t) as u8, 255)
        });
        text(c, look, "ไผ่", 13.0, av.x + 10, av.y + 25, (4, 40, 28), true);
        text(c, look, "ไผ่ทดสอบ", 13.0, me.x + 58, me.y + 24, TEXT, true);
        text(c, look, "เจ้าของเครื่อง · Phai ID", 11.0, me.x + 58, me.y + 41, DIM, false);
        let pages = ["หน้าแรก", "ระบบ", "เครือข่าย", "หน้าตา", "โปรแกรม", "ผู้ใช้", "เวลาและภาษา", "โปรแกรม Windows", "อัปเดต"];
        let mut y = me.bottom() + 14;
        for (k, name) in pages.iter().enumerate() {
            let r = Rect::new(side.x + 10, y, side.w - 20, 34);
            let on = k == 1;
            if on {
                c.round(r, 8.0, |_, _, _| rgba(52, 211, 153, 70));
            } else if r.contains(pointer.0, pointer.1) {
                c.round(r, 8.0, |_, _, _| rgba(255, 255, 255, 18));
            }
            let (ic, col) = TILE[k];
            tile(c, look, Rect::new(r.x + 8, r.y + 6, 22, 22), ic, col);
            text(c, look, name, 13.0, r.x + 40, r.y + 22, if on { (240, 255, 248) } else { TEXT }, on);
            y += 36;
        }
        // the page: its name large, then groups
        let body = Rect::new(side.right() + 28, win.y + 22, win.right() - side.right() - 56, win.h - 44);
        tile(c, look, Rect::new(body.x, body.y + 4, 40, 40), "settings", TILE[1].1);
        text(c, look, "ระบบ", 22.0, body.x + 54, body.y + 28, TEXT, true);
        text(c, look, "จอ ตัวอักษร เสียง และพลังงาน", 11.5, body.x + 54, body.y + 44, DIM, false);
        let rh = 54;
        // จอภาพ
        let mut gy = body.y + 66;
        text(c, look, "จอภาพ", 11.5, body.x + 4, gy, DIM, true);
        let g = Rect::new(body.x, gy + 8, body.w, rh * 2);
        group(c, g, 2, rh);
        let r0 = Rect::new(g.x, g.y, g.w, rh);
        row(c, look, r0, "window", (37, 99, 235), "ความละเอียด", "ตามจอ · 1920 × 1080");
        chip(c, look, Rect::new(r0.right() - 214, r0.y + 11, 200, 32), "ตามจอ (1920 × 1080)");
        let r1 = Rect::new(g.x, g.y + rh, g.w, rh);
        row(c, look, r1, "add", (124, 58, 237), "ขนาดการแสดงผล", "ทุกอย่างบนจอ");
        segmented(c, look, Rect::new(r1.right() - 334, r1.y + 12, 320, 30), &["ตามจอ", "100%", "125%", "150%", "200%"], 3);
        // ตัวอักษร
        gy = g.bottom() + 30;
        text(c, look, "ตัวอักษร", 11.5, body.x + 4, gy, DIM, true);
        let g = Rect::new(body.x, gy + 8, body.w, rh + 40);
        group(c, g, 1, rh);
        let r2 = Rect::new(g.x, g.y, g.w, rh);
        row(c, look, r2, "edit", (14, 116, 144), "ขนาดตัวอักษร", "16 px");
        slider(c, look, Rect::new(r2.right() - 334, r2.y + 12, 320, 30), 0.38, "edit", "edit");
        text(c, look, "ตัวอย่าง: ภาษาไทย น้ำ ที่ ปิ่น ญุ่ง Aa 123", 13.0, g.x + 56, g.y + rh + 22, (190, 230, 210), false);
        // เสียง
        gy = g.bottom() + 30;
        text(c, look, "เสียง", 11.5, body.x + 4, gy, DIM, true);
        let g = Rect::new(body.x, gy + 8, body.w, rh * 2);
        group(c, g, 2, rh);
        let r3 = Rect::new(g.x, g.y, g.w, rh);
        row(c, look, r3, "sound", (219, 39, 119), "ระดับเสียง", "ลำโพงในเครื่อง");
        slider(c, look, Rect::new(r3.right() - 334, r3.y + 12, 320, 30), 0.65, "sound", "sound");
        let r4 = Rect::new(g.x, g.y + rh, g.w, rh);
        row(c, look, r4, "mute", (100, 116, 139), "ปิดเสียง", "");
        switch(c, Rect::new(r4.right() - 60, r4.y + 15, 46, 26), false);
        // พลังงาน
        gy = g.bottom() + 30;
        text(c, look, "พลังงาน", 11.5, body.x + 4, gy, DIM, true);
        let g = Rect::new(body.x, gy + 8, body.w, rh);
        group(c, g, 1, rh);
        let r5 = Rect::new(g.x, g.y, g.w, rh);
        row(c, look, r5, "saver", (16, 185, 129), "ประหยัดแบต", "เมื่อแบตเหลือน้อยกว่า 20%");
        switch(c, Rect::new(r5.right() - 60, r5.y + 15, 46, 26), true);
    }

    /// The Phai menu in the newer look: rounder, more room, the keys as key caps, coloured tiles.
    pub fn phai_menu(c: &mut Canvas, look: &mut Look, pointer: (i32, i32)) {
        let rows: [Option<(&str, &str, (u8, u8, u8), &str)>; 15] = [
            Some(("help", "เกี่ยวกับเครื่องนี้", (100, 116, 139), "")),
            None,
            Some(("settings", "แผงควบคุม", (71, 85, 105), "Win I")),
            Some(("install", "ศูนย์โปรแกรม", (16, 185, 129), "")),
            None,
            Some(("clock", "รายการล่าสุด", (219, 39, 119), ">")),
            None,
            Some(("close", "บังคับปิดโปรแกรม", (220, 38, 38), "Ctrl Alt Esc")),
            None,
            Some(("night", "พักเครื่อง", (79, 70, 229), "")),
            Some(("restart", "เริ่มใหม่", (37, 99, 235), "")),
            Some(("power", "ปิดเครื่อง", (220, 38, 38), "")),
            None,
            Some(("key", "ล็อกหน้าจอ", (234, 88, 12), "Win L")),
            Some(("user", "ออกจากระบบ ไผ่ทดสอบ", (100, 116, 139), "")),
        ];
        // square, hanging from the menu bar itself, no gap (the owner: "ไม่ต้องมี เหลี่ยมเป็นกลมๆ
        // เอาเป็น เหลี่ยมๆ ออกมาจาก menu เลย ให้ชิดติดกันกับ menu เลย"); the bamboo's own place on the
        // bar lit in the menu's colour, so the two are one piece
        let h: i32 = rows.iter().map(|r| if r.is_some() { 34 } else { 9 }).sum::<i32>() + 8;
        let start = menubar(c.logical().w).start;
        let p = Rect::new(start.x, menubar_h(), 320, h);
        // see-through, as the menu bar is: frosted glass (the owner: "over ก้โปร่งแสงด้วย")
        // the menu bar's own glass and its own line (the owner: "เส้นขอบ เหมือน เส้นขอบเมนูด้านบน")
        let edge = EDGE;
        // the bamboo's place and the menu: one sheet of the same frost, no line between them
        c.frost(Rect::new(start.x, 0, start.w, menubar_h()), &look.frosted, 0.55);
        icon(c, look, "mark-18", start.x + 6, (menubar_h() - 18) / 2, EMERALD);
        text(c, look, "ไผ่", 13.0, start.x + 28, mb_base(), TEXT, false);
        c.shadow(p, 0.0, 22.0, 10, 0.6);
        c.frost(p, &look.frosted, 0.55);
        // its outline, all in the bar's line: around the bamboo's place and down around the menu
        c.fill(Rect::new(p.x, 0, 1, p.bottom()), edge);
        c.fill(Rect::new(start.right() - 1, 0, 1, menubar_h()), edge);
        c.fill(Rect::new(start.right() - 1, menubar_h() - 1, p.right() - start.right() + 1, 1), edge);
        c.fill(Rect::new(p.right() - 1, menubar_h() - 1, 1, p.h + 1), edge);
        c.fill(Rect::new(p.x, p.bottom() - 1, p.w, 1), edge);
        let mut y = p.y + 4;
        for r in rows.iter() {
            match r {
                None => {
                    c.fill(Rect::new(p.x + 12, y + 4, p.w - 24, 1), edge);
                    y += 9;
                }
                Some((ic, words, col, keys)) => {
                    // the row under the pointer: a square bar, edge to edge
                    let row = Rect::new(p.x + 1, y, p.w - 2, 34);
                    let lit = row.contains(pointer.0, pointer.1);
                    if lit {
                        c.fill(row, rgba(52, 211, 153, 80));
                    }
                    tile(c, look, Rect::new(row.x + 12, row.y + 6, 22, 22), ic, *col);
                    text(c, look, words, 13.0, row.x + 44, row.y + 22, if lit { (255, 255, 255) } else { TEXT }, false);
                    if *keys == ">" {
                        icon(c, look, "forward-16", row.right() - 26, row.y + 9, if lit { (255, 255, 255) } else { DIM });
                    } else if !keys.is_empty() {
                        // each key as a small cap
                        let mut x = row.right() - 10;
                        for k in keys.split(' ').rev() {
                            let w = look.width(k, 10.5, false) as i32 + 12;
                            x -= w;
                            let cap = Rect::new(x, row.y + 8, w, 18);
                            c.fill(cap, rgba(255, 255, 255, if lit { 60 } else { 22 }));
                            text(c, look, k, 10.5, cap.x + 6, cap.y + 13, if lit { (255, 255, 255) } else { DIM }, false);
                            x -= 4;
                        }
                    }
                    y += 34;
                }
            }
        }
    }

    /// Draft (the owner, 2026-12-06: "ปุ่มเครื่องคิดเลขน่ะ ทำเล็กๆ หน่อย ทำเป็น advance calculator ได้ไหม"):
    /// เครื่องคิดเลข with small keys, the scientific ones at the left in clear glass, the digits as
    /// drops, = in emerald; องศา/เรเดียน as a segmented choice; the sum being made above the answer,
    /// and the last answers in a narrow list at the right.
    pub fn calculator(c: &mut Canvas, look: &mut Look, at: (i32, i32)) {
        let th = title_h();
        let f = Rect::new(at.0, at.1, 580, 372);
        c.shadow(f, FRAME_R, 26.0, 10, 0.6);
        c.frost_round(f, FRAME_R, &look.frosted, 0.5);
        c.round(f, FRAME_R, |_, _, d| if d > -1.0 { EDGE } else { 0 });
        icon(c, look, "mark-18", f.x + 10, f.y + (th - 18) / 2, EMERALD);
        text(c, look, "เครื่องคิดเลข", 13.0, f.x + 34, f.y + th * 2 / 3, TEXT, true);
        let content = Rect::new(f.x, f.y + th, f.w, f.h - th);
        let colors = [(255, 95, 87), (40, 200, 120), (254, 188, 46)];
        for k in 0..3 {
            let b = button(content, k);
            let col = colors[k as usize];
            c.round(b, b.w as f32 / 2.0, |_, _, _| rgba(col.0, col.1, col.2, 240));
        }
        let key = |c: &mut Canvas, look: &mut Look, r: Rect, words: &str, kind: u8| {
            let rad = r.h as f32 / 2.0;
            match kind {
                // = : emerald in the water
                0 => c.water(r, rad, (16, 185, 129), 0.45),
                // digits
                1 => c.water(r, rad, (255, 255, 255), 0.06),
                // operators: a little more light
                2 => c.water(r, rad, (255, 255, 255), 0.14),
                // scientific: quieter glass
                _ => c.round(r, rad, |_, _, d| if d > -1.0 { rgba(150, 255, 200, 40) } else { rgba(255, 255, 255, 8) }),
            }
            let size = if kind == 3 { 12.5 } else { 14.0 };
            let w = look.width(words, size, false) as i32;
            text(c, look, words, size, r.x + (r.w - w) / 2, r.y + r.h / 2 + 5, if kind == 3 { (190, 230, 210) } else { TEXT }, false);
        };
        // the answer: the sum being made, small, then the answer, large, at the right
        let calc_w = 416;
        let left = content.x + 16;
        let sw = look.width("sin(30) × 2 + √16 =", 13.0, false) as i32;
        text(c, look, "sin(30) × 2 + √16 =", 13.0, left + calc_w - 16 - sw, content.y + 26, DIM, false);
        let ans = "5";
        let aw = look.width(ans, 34.0, true) as i32;
        text(c, look, ans, 34.0, left + calc_w - 16 - aw, content.y + 66, TEXT, true);
        // องศา / เรเดียน and the memory, a quiet row
        let seg = Rect::new(left, content.y + 82, 150, 24);
        c.round(seg, 12.0, |_, _, _| rgba(0, 0, 0, 70));
        let half = Rect::new(seg.x + 2, seg.y + 2, 73, 20);
        c.round(half, 10.0, |_, _, _| rgba(52, 211, 153, 235));
        let (dw, rw) = (look.width("องศา", 12.0, false) as i32, look.width("เรเดียน", 12.0, false) as i32);
        text(c, look, "องศา", 12.0, half.x + (73 - dw) / 2, half.y + 15, (4, 40, 28), false);
        text(c, look, "เรเดียน", 12.0, seg.x + 77 + (73 - rw) / 2, half.y + 15, TEXT, false);
        for (n, m) in ["MC", "MR", "M+", "M−"].iter().enumerate() {
            let r = Rect::new(left + 200 + n as i32 * 50, content.y + 82, 44, 24);
            key(c, look, r, m, 3);
        }
        // the keys: seven across, five down, 50 x 30 each
        let rows = [
            [("sin", 3), ("cos", 3), ("tan", 3), ("C", 2), ("", 2), ("%", 2), ("÷", 2)],
            [("ln", 3), ("log", 3), ("√", 3), ("7", 1), ("8", 1), ("9", 1), ("×", 2)],
            [("x²", 3), ("xⁿ", 3), ("1/x", 3), ("4", 1), ("5", 1), ("6", 1), ("−", 2)],
            [("(", 3), (")", 3), ("n!", 3), ("1", 1), ("2", 1), ("3", 1), ("+", 2)],
            [("π", 3), ("e", 3), ("Ans", 3), ("±", 1), ("0", 1), (".", 1), ("=", 0)],
        ];
        let (kw, kh, gx, gy) = (52, 30, 6, 10);
        let top = content.y + 122;
        for (r, row) in rows.iter().enumerate() {
            for (k, (words, kind)) in row.iter().enumerate() {
                let x = left + k as i32 * (kw + gx) + if k >= 3 { 8 } else { 0 };
                let kr = Rect::new(x, top + r as i32 * (kh + gy), kw, kh);
                key(c, look, kr, words, *kind);
                // ⌫: the back icon (no font has the sign)
                if words.is_empty() {
                    icon(c, look, "back-16", kr.x + (kw - 16) / 2, kr.y + (kh - 16) / 2, TEXT);
                }
            }
        }
        // the last answers, a narrow list at the right, a line before it
        let hx = left + calc_w + 12;
        c.fill(Rect::new(hx - 10, content.y + 12, 1, content.h - 24), rgba(150, 255, 200, 34));
        text(c, look, "ที่คิดไว้", 12.0, hx, content.y + 26, DIM, false);
        for (n, (sum, a)) in [("sin(30) × 2 + √16", "5"), ("1250 × 7%", "87.5"), ("2¹⁰", "1024"), ("π × 3²", "28.274")].iter().enumerate() {
            let y = content.y + 52 + n as i32 * 44;
            text(c, look, sum, 11.5, hx, y, DIM, false);
            text(c, look, a, 14.0, hx, y + 19, TEXT, false);
        }
    }

    /// Draft (the owner, 2026-12-06: "ทุกหน้าต่าง จะต้องมี max/min/close และ ปุ่ม ต้องทำใหม่ ให้สวยกว่านี้
    /// และทันสมัยกว่านี้ และ note จะต้องมี เมนูไฟล์ เหมือน notepad"): a program's window with its three
    /// buttons drawn as signs on the right (close lit red under the pointer), สมุดจด with a menu row
    /// and ไฟล์ open, and a small window of the newer buttons and boxes (ค้นหาและแทนที่).
    pub fn windows(c: &mut Canvas, look: &mut Look) {
        let th = title_h();
        // a window: frost, the bar's line as its rim, the title, the three buttons
        let window = |c: &mut Canvas, look: &mut Look, f: Rect, title: &str, buttons: usize, lit: Option<usize>| {
            c.shadow(f, FRAME_R, 26.0, 10, 0.6);
            c.frost_round(f, FRAME_R, &look.frosted, 0.5);
            c.round(f, FRAME_R, |_, _, d| if d > -1.0 { EDGE } else { 0 });
            icon(c, look, "mark-18", f.x + 10, f.y + (th - 18) / 2, EMERALD);
            text(c, look, title, 13.0, f.x + 34, f.y + th * 2 / 3, TEXT, true);
            // the three lights as they are (the owner: "max/min/close ที่เป็นของเดิม"); close the
            // far right, a small window only that one; `lit`: the pointer on them, signs shown
            let content = Rect::new(f.x, f.y + title_h(), f.w, f.h - title_h());
            let colors = [(255, 95, 87), (40, 200, 120), (254, 188, 46)];
            for k in 0..buttons as i32 {
                let b = button(content, k);
                let col = colors[k as usize];
                let (cx, cy) = (b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0);
                c.round(b, b.w as f32 / 2.0, |x, y, _| {
                    let l = 1.0 - (((x as f32 - cx).powi(2) + (y as f32 - cy + 2.5).powi(2)).sqrt() / 7.0).min(1.0);
                    let add = (l * 60.0) as u16;
                    rgba((col.0 as u16 + add).min(255) as u8, (col.1 as u16 + add).min(255) as u8, (col.2 as u16 + add).min(255) as u8, 240)
                });
                if lit.is_some() {
                    let m = 0x70_000000u32 | 0x0C_1810;
                    match k {
                        0 => {
                            for d in -2..=2 {
                                c.fill(Rect::new(b.x + 5 + d, b.y + 5 + d, 2, 2), m);
                                c.fill(Rect::new(b.x + 5 + d, b.y + 5 - d, 2, 2), m);
                            }
                        }
                        1 => {
                            c.fill(Rect::new(b.x + 3, b.y + 5, 6, 2), m);
                            c.fill(Rect::new(b.x + 5, b.y + 3, 2, 6), m);
                        }
                        _ => c.fill(Rect::new(b.x + 3, b.y + 5, 6, 2), m),
                    }
                }
            }
        };
        // keys as small caps, right-aligned at `right`
        let caps = |c: &mut Canvas, look: &mut Look, keys: &str, right: i32, base: i32| {
            let mut x = right;
            for k in keys.split(' ').rev() {
                let w = look.width(k, 11.0, false) as i32 + 10;
                x -= w;
                let cap = Rect::new(x, base - 14, w, 18);
                c.round(cap, 4.0, |_, _, d| if d > -1.0 { rgba(150, 255, 200, 50) } else { rgba(255, 255, 255, 14) });
                text(c, look, k, 11.0, x + 5, base - 1, DIM, false);
                x -= 4;
            }
        };

        // สมุดจด
        let f = Rect::new(70, 70, 700, 470);
        window(c, look, f, "สมุดจด.txt – สมุดจด", 3, Some(2));
        // the menu row, as Notepad's
        let my = f.y + th;
        let mut x = f.x + 8;
        let mut file_item = Rect::default();
        for (k, m) in ["ไฟล์", "แก้ไข", "รูปแบบ", "มุมมอง"].iter().enumerate() {
            let w = look.width(m, 13.0, false) as i32 + 20;
            let r = Rect::new(x, my + 2, w, 26);
            if k == 0 {
                c.round(r, 6.0, |_, _, _| rgba(52, 211, 153, 70));
                file_item = r;
            }
            text(c, look, m, 13.0, x + 10, my + 20, TEXT, false);
            x += w + 2;
        }
        // the page: edge to edge under the menu row, a quiet line between
        let page = Rect::new(f.x + 1, my + 31, f.w - 2, f.h - th - 31 - 28);
        c.fill(Rect::new(f.x + 1, my + 30, f.w - 2, 1), EDGE);
        c.fill(page, rgba(8, 20, 14, 235));
        let lines = ["บันทึกประชุม วันจันทร์ที่ 7 ธันวาคม", "", "– ย้ายเครื่องในห้องบัญชีมาใช้ไผ่ทั้งหมด", "– ทดลองโน้ตบุ๊กก่อน แล้วค่อยลงเครื่องอื่น", "– ภาษาไทย: สระ วรรณยุกต์ น้ำ ที่ ปั่น ญุ่ง ถูกที่"];
        for (n, l) in lines.iter().enumerate() {
            text(c, look, l, 14.0, page.x + 16, page.y + 28 + n as i32 * 24, TEXT, false);
        }
        c.fill(Rect::new(page.x + 16 + look.width(lines[4], 14.0, false) as i32 + 1, page.y + 12 + 4 * 24, 2, 20), rgba(52, 211, 153, 255));
        // the status row
        let sy = f.bottom() - 28;
        c.fill(Rect::new(f.x + 1, sy, f.w - 2, 1), EDGE);
        let status = "บรรทัด 5, ตัวที่ 36   ·   182 ตัวอักษร   ·   100%   ·   UTF-8";
        text(c, look, status, 12.0, f.x + 14, sy + 19, DIM, false);
        // ไฟล์ open: square, hanging from its word, the bar's frost and line (as the Phai menu)
        let rows: [Option<(&str, &str)>; 10] = [
            Some(("หน้าใหม่", "Ctrl N")),
            Some(("หน้าต่างใหม่", "Ctrl Shift N")),
            Some(("เปิด…", "Ctrl O")),
            Some(("บันทึก", "Ctrl S")),
            Some(("บันทึกเป็น…", "Ctrl Shift S")),
            None,
            Some(("ตั้งค่าหน้ากระดาษ…", "")),
            Some(("พิมพ์…", "Ctrl P")),
            None,
            Some(("ปิดหน้าต่าง", "Ctrl W")),
        ];
        let mh: i32 = rows.iter().map(|r| if r.is_some() { 32 } else { 9 }).sum::<i32>() + 8;
        let m = Rect::new(file_item.x, file_item.bottom() + 2, 290, mh);
        c.shadow(m, 0.0, 22.0, 10, 0.6);
        c.frost(m, &look.frosted, 0.9);
        c.fill(Rect::new(m.x, m.y, m.w, 1), EDGE);
        c.fill(Rect::new(m.x, m.bottom() - 1, m.w, 1), EDGE);
        c.fill(Rect::new(m.x, m.y, 1, m.h), EDGE);
        c.fill(Rect::new(m.right() - 1, m.y, 1, m.h), EDGE);
        let mut y = m.y + 4;
        for (n, r) in rows.iter().enumerate() {
            match r {
                None => {
                    c.fill(Rect::new(m.x + 12, y + 4, m.w - 24, 1), EDGE);
                    y += 9;
                }
                Some((words, keys)) => {
                    let row = Rect::new(m.x + 1, y, m.w - 2, 32);
                    let lit = n == 3;
                    if lit {
                        c.fill(row, rgba(52, 211, 153, 80));
                    }
                    text(c, look, words, 13.0, row.x + 16, row.y + 21, if lit { (255, 255, 255) } else { TEXT }, false);
                    if !keys.is_empty() {
                        caps(c, look, keys, row.right() - 10, row.y + 22);
                    }
                    y += 32;
                }
            }
        }

        // ค้นหาและแทนที่: the newer buttons and boxes; a small window: its close button only
        let d = Rect::new(820, 150, 400, 214);
        window(c, look, d, "ค้นหาและแทนที่", 1, None);
        let field = |c: &mut Canvas, look: &mut Look, r: Rect, words: &str, focus: bool| {
            c.round(r, 8.0, |_, _, dd| {
                if focus && dd > -2.0 {
                    rgba(52, 211, 153, 255)
                } else if dd > -1.0 {
                    rgba(150, 255, 200, 46)
                } else {
                    rgba(0, 0, 0, 90)
                }
            });
            text(c, look, words, 13.0, r.x + 12, r.y + 21, TEXT, false);
            if focus {
                c.fill(Rect::new(r.x + 12 + look.width(words, 13.0, false) as i32 + 1, r.y + 8, 1, 16), rgba(52, 211, 153, 255));
            }
        };
        text(c, look, "ค้นหา", 13.0, d.x + 20, d.y + th + 34, DIM, false);
        field(c, look, Rect::new(d.x + 92, d.y + th + 14, d.w - 112, 32), "ห้องบัญชี", true);
        text(c, look, "แทนที่ด้วย", 13.0, d.x + 20, d.y + th + 76, DIM, false);
        field(c, look, Rect::new(d.x + 92, d.y + th + 56, d.w - 112, 32), "ฝ่ายบัญชี", false);
        // a tick box, then the buttons: the main one emerald, the others glass with a hairline
        let tb = Rect::new(d.x + 92, d.y + th + 102, 18, 18);
        c.round(tb, 5.0, |_, _, _| rgba(16, 185, 129, 255));
        icon(c, look, "ok-16", tb.x + 1, tb.y + 1, (255, 255, 255));
        text(c, look, "ตรงตัวพิมพ์เล็กใหญ่", 13.0, tb.right() + 8, tb.y + 14, TEXT, false);
        // a button: a drop of water (as a phone's clear glass): what is below seen through it, bent
        // at its rim, lit along its top; the main one with a little emerald in the water
        let btn = |c: &mut Canvas, look: &mut Look, r: Rect, words: &str, kind: u8| {
            let rad = r.h as f32 / 2.0;
            if kind != 3 {
                c.shadow(r, rad, 6.0, 2, 0.22);
            }
            match kind {
                0 => c.water(r, rad, (16, 185, 129), 0.42),
                1 => c.water(r, rad, (255, 255, 255), 0.04),
                2 => c.water(r, rad, (255, 255, 255), 0.12),
                _ => c.round(r, rad, |_, _, dd| if dd > -1.0 { rgba(255, 255, 255, 30) } else { 0 }),
            }
            let colour = match kind {
                0 => (255, 255, 255),
                3 => (110, 140, 122),
                _ => TEXT,
            };
            let w = look.width(words, 12.5, false) as i32;
            text(c, look, words, 12.5, r.x + (r.w - w) / 2, r.y + r.h / 2 + 5, colour, false);
        };
        let by = d.bottom() - 44;
        btn(c, look, Rect::new(d.right() - 20 - 300, by, 96, 26), "ค้นหาถัดไป", 0);
        btn(c, look, Rect::new(d.right() - 20 - 196, by, 76, 26), "แทนที่", 2);
        btn(c, look, Rect::new(d.right() - 20 - 112, by, 112, 26), "แทนที่ทั้งหมด", 1);

        // under it: the buttons as they are kept in every form (Studio's button, newer)
        let k = Rect::new(820, 384, 400, 100);
        c.frost_round(k, 12.0, &look.frosted, 0.5);
        c.round(k, 12.0, |_, _, dd| if dd > -1.0 { EDGE } else { 0 });
        text(c, look, "ปุ่มแบบใหม่ทุกฟอร์ม: หลัก · ธรรมดา · ชี้อยู่ · ใช้ไม่ได้", 12.0, k.x + 16, k.y + 24, DIM, false);
        btn(c, look, Rect::new(k.x + 16, k.y + 48, 72, 26), "ตกลง", 0);
        btn(c, look, Rect::new(k.x + 96, k.y + 48, 72, 26), "ยกเลิก", 1);
        btn(c, look, Rect::new(k.x + 176, k.y + 48, 72, 26), "ชี้อยู่", 2);
        btn(c, look, Rect::new(k.x + 256, k.y + 48, 80, 26), "ใช้ไม่ได้", 3);
        // and on the bamboo itself, to see the water bend what is below
        btn(c, look, Rect::new(k.x + 16, k.bottom() + 24, 96, 30), "ตกลง", 0);
        btn(c, look, Rect::new(k.x + 124, k.bottom() + 24, 96, 30), "ยกเลิก", 1);
        btn(c, look, Rect::new(k.x + 232, k.bottom() + 24, 96, 30), "ชี้อยู่", 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn thai_time() {
        // 2026-12-02 12:00 UTC = 19:00 in Thailand, a Wednesday, 2569 BE
        let w = When::from_unix(1_796_212_800);
        assert_eq!((w.hour, w.minute, w.day, w.month, w.year_be, DAYS[w.weekday]), (19, 0, 2, 11, 2569, "พุธ"));
        let w = When::from_unix(0);
        assert_eq!((w.hour, w.day, w.month, w.year_be, DAYS[w.weekday]), (7, 1, 0, 2513, "พฤหัสบดี"));
    }

    #[test]
    fn search_finds_thai_and_english() {
        let at = |c: &str| app_index(c).unwrap();
        assert!(find("firefox").is_empty() && find("thunder").is_empty() && find("office").is_empty(), "none of them on Phai (2026-12-06)");
        assert_eq!(find("คลิก"), vec![at("weston-clickdot")]);
        assert_eq!(find("ล็อก"), vec![at("lock")]);
        assert_eq!(find("ผู้ดูแล"), vec![at("admin-terminal")]);
        assert_eq!(find("เครื่องคิด"), vec![at("phai-calc")]);
        assert_eq!(find("ไฟล์"), vec![at("phai-files")]);
        assert_eq!(find("").len(), apps().len());
        assert!(find("zzz").is_empty());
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
        assert_eq!(part(c, 498, 398), Some(Part::Grip));
        assert_eq!(part(c, 50, 50), None);
    }

    /// จัดการเซิร์ฟเวอร์: every page's controls inside the window, and the edition's programs.
    #[test]
    fn the_server_manager() {
        let r = Rect::new(50, 60, SERVER_W, SERVER_H - 30);
        for page in 0..SERVER_PAGES.len() {
            let s = ServerView { page, ..ServerView::default() };
            for (b, k) in server_controls(r, &s) {
                assert!(b.x >= r.x && b.right() <= r.right() && b.y >= r.y && b.bottom() <= r.bottom(), "page {page} {k:?} {b:?}");
            }
        }
        // (the edition itself is a switch for the whole program; tests run side by side, so the
        // lists are checked as they are)
        assert_eq!((apps_for(true)[0].cmd, apps_for(true)[1].cmd, SERVER_DESK_ICONS.len()), ("programs", "settings", 4), "ไผ่ first, then แผงควบคุม");
        assert_eq!(SERVER_DESK_ICONS[3].cmd, "setup", "the installer last, hidden once installed");
        assert!(!apps_for(true).iter().any(|a| a.cmd.contains("libreoffice") || a.cmd == "firefox"), "no Desktop programs on the Server");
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
        let r = Rect::new(100, 100, SETUP_W, SETUP_H - 30);
        let mut s = Setup { page: 4, ..Setup::default() };
        let ctl = setup_controls(r, &s);
        // four fields, back, install, and the two passwords' eyes (found first: inside their fields)
        assert_eq!(ctl.len(), 8);
        let last = ctl.iter().find(|(_, k)| *k == Ctl::Field(3)).unwrap().0;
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
        // the disk page leads to the person's page, and back to the first card
        let zero = setup_controls(r, &Setup::default());
        assert!(zero.iter().any(|(_, k)| *k == Ctl::Next) && zero.iter().any(|(_, k)| *k == Ctl::Back));
        assert!(!zero.iter().any(|(_, k)| *k == Ctl::Try), "ลองใช้ก่อน is on the first card");
    }

    /// The first card (the owner, 2026-12-08): the language, the machine's name, the time zone and
    /// the Thai keyboard, each in its row inside the window, none over another or the buttons.
    #[test]
    fn the_first_card() {
        let r = Rect::new(100, 100, SETUP_W, SETUP_H - 30);
        for try_first in [true, false] {
            let s = Setup { page: 6, try_first, machine: "phai-desktop".into(), ..Setup::default() };
            let ctl = setup_controls(r, &s);
            let kinds: Vec<Ctl> = ctl.iter().map(|(_, k)| *k).collect();
            let mut want = vec![Ctl::Lang(0), Ctl::Lang(1), Ctl::Field(MACHINE_FIELD), Ctl::Zone(false), Ctl::Zone(true), Ctl::Layout(0), Ctl::Layout(1)];
            if try_first {
                want.push(Ctl::Try);
            }
            want.push(Ctl::Next);
            assert_eq!(kinds, want);
            assert!(ctl.iter().all(|(b, _)| b.x >= r.x && b.right() <= r.right() && b.y >= r.y && b.bottom() <= r.bottom()), "{ctl:?}");
            // none overlaps another but the zone's arrows, which sit inside its box (no control)
            for (i, (a, ka)) in ctl.iter().enumerate() {
                for (b, kb) in &ctl[i + 1..] {
                    let apart = a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                    assert!(apart, "{ka:?} {a:?} over {kb:?} {b:?}");
                }
            }
            // the rows above the buttons, the labels' column left of them
            let next = ctl.iter().find(|(_, k)| *k == Ctl::Next).unwrap().0;
            assert!(setup_rows(r).iter().all(|row| row.bottom() + 8 <= next.y && row.x >= r.x + 160));
            assert_eq!(s.machine_problem(), None);
        }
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
            assert!(!th.is_empty() && !en.is_empty() && en.is_ascii());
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

    /// A maximized window: the whole width, from under the menu bar to the top of the dock.
    #[test]
    fn maximized_fills_the_screen() {
        let m = maximized(1280, 800);
        assert_eq!((m.x, m.y, m.w), (0, menubar_h() + title_h(), 1280));
        assert_eq!(m.bottom(), dock(1280, 800, dock_apps(), 0).dock.y, "down to the dock's top");
    }

    /// Snap's zones: halves meet and fill the work area; the edges and corners; the menu inside
    /// the screen with every zone of every layout.
    #[test]
    fn snap_zones() {
        let (l, r) = (zone_outer(1280, 800, (0, 0, 6, 12)), zone_outer(1280, 800, (6, 0, 6, 12)));
        let m = maximized(1280, 800);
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
        let (p, zones) = snap_menu(Rect::new(1000, 100, 270, 200), 1280);
        assert!(p.right() <= 1280 - 8 && p.x >= 8);
        assert_eq!(zones.len(), 2 + 2 + 3 + 4);
        assert!(zones.iter().all(|(_, _, z)| z.x >= p.x && z.right() <= p.right() && z.bottom() <= p.bottom()));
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

    /// The Phai menu: every row inside, the groups in their order, its recent programs beside it.
    #[test]
    fn the_phai_menu() {
        let (p, rows) = phai_menu();
        assert_eq!(rows.len(), 10);
        assert!(rows.iter().all(|(r, _)| r.x >= p.x && r.right() <= p.right() && r.bottom() <= p.bottom()));
        assert_eq!((rows[0].1, rows[9].1), (PhaiItem::About, PhaiItem::Logout));
        assert!(rows.windows(2).all(|w| w[0].0.bottom() <= w[1].0.y), "one under another");
        let (m, places) = recent_menu(3);
        assert_eq!(places.len(), 3);
        assert_eq!(m.x, p.right() - 1, "against the menu's right edge, sharing its line");
        assert_eq!(p.y, menubar_h(), "hanging from the menu bar, no gap");
        let rec = rows.iter().find(|(_, it)| *it == PhaiItem::Recent).unwrap().0;
        assert!(recent_open((rec.x + 20, rec.y + 10), 3) && recent_open((m.x + 10, m.y + 10), 3) && !recent_open((rec.x, rec.y - 40), 3));
        assert_eq!(recent_menu(0).1.len(), 1, "a row saying nothing was opened yet");
    }

    /// One bamboo in the dock: ไผ่ (the programs) only.
    #[test]
    fn one_bamboo_in_the_dock() {
        let icons: Vec<&str> = apps_for(false)[..dock_apps()].iter().map(|a| a.icon).collect();
        assert_eq!(icons.iter().filter(|i| **i == "help").count(), 1, "{icons:?}");
    }

    #[test]
    fn the_dock_is_in_the_middle() {
        let d = dock(1280, 800, 7, 2);
        assert_eq!(d.dock.x + d.dock.w / 2, 640);
        assert_eq!(d.dock.bottom(), 800 - DOCK_GAP);
        assert!(d.wins[0].x > d.apps[6].right() + 10);
        // seventeen windows open (seen on the VM, 2026-12-03): the dock still fits the screen
        let d = dock(1280, 800, dock_apps(), 17);
        assert!(d.dock.x >= 20 && d.dock.right() <= 1260, "{:?}", d.dock);
        assert!(d.wins.len() < 17);
    }

    #[test]
    fn a_screenshot_is_named_by_its_thai_time() {
        // 2026-12-04 00:55:12 UTC is 07:55:12 in Thailand, 2569 in the Thai year
        assert_eq!(shot_name(1_796_345_712), "ภาพหน้าจอ 2569-12-04 07.55.12.png");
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
        let (what, argv) = OwnerAsk::Share("/srv/งาน".into()).plan();
        assert_eq!((what.as_str(), argv), ("แชร์โฟลเดอร์ งาน", vec!["phai-files".to_string(), "--share".into(), "/srv/งาน".into()]));
        assert_eq!(OwnerAsk::Notes("/etc/hosts".into(), Some("/d".into())).plan().1, vec!["phai-notes".to_string(), "/etc/hosts".into(), "--draft".into(), "/d".into()]);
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
        assert_eq!(frame_interval(60).as_micros(), 16_666);
        assert_eq!(frame_interval(0), frame_interval(60));
        assert_eq!(frame_interval(1000), frame_interval(240), "an odd number kept within 240");
    }

    #[test]
    fn trying_takes_the_desktop_s_scale() {
        assert_eq!(start_scale(true, None, 2032, 1422, 0), 225, "installing: the installer fills the screen");
        let pct = start_scale(false, None, 2032, 1422, 0) as u32;
        assert!(2032 * 100 / pct >= 1280 && 1422 * 100 / pct >= 800, "the desktop: room for ไฟล์ and more ({pct} %)");
    }

    #[test]
    fn windows_group_by_program() {
        let calc = app_index("phai-calc").unwrap();
        assert_eq!(owner("phai-calc", "เครื่องคิดเลข"), Owner::App(calc), "Phai's own calculator (phai-app's app id)");
        assert_eq!(owner("phai-files", "เอกสาร"), Owner::App(app_index("phai-files").unwrap()), "ไฟล์, phai-app's app id");
        assert_eq!(owner("winefile.exe", "Wine File Manager"), Owner::App(app_index("wine winefile").unwrap()));
        assert_eq!(owner("org.mozilla.firefox", "x"), Owner::Other("org.mozilla.firefox".into()), "not one of Phai's programs");
        assert_eq!(owner("", "weston-flower"), Owner::Other("weston-flower".into()));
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
        assert_eq!(pins_among(apps_for(true), None, 4), vec![0, 1, 2, 3]);
        // ไผ่ unpinned by a hand-written file, a program twice, one no longer installed
        let p = pins_among(list, Some(&s(&["foot", "phai-calc", "foot", "gone-program", "phai-files"])), DOCK_APPS);
        let cmds: Vec<&str> = p.iter().map(|&i| list[i].cmd).collect();
        assert_eq!(cmds, ["programs", "foot", "phai-calc", "phai-files"]);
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
        let p = Settings::parse("thai_layout = pattachote\nwine_wayland = no\nunknown = 1\n");
        assert_eq!((p.thai_layout, p.wine_wayland), (1, false));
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
    }

    #[test]
    fn desktop_icons_stay_clear() {
        let live = desk_icons(1280, true, 40);
        let disk = desk_icons(1280, false, 40);
        assert_eq!((icon_step(28, true), icon_step(28, false), icon_step(64, true), icon_step(20, false)), (32, 24, 64, 20));
        assert!(desk_icons(1280, true, 40).iter().all(|(r, _)| r.bottom() < 800 - BOTTOM), "bigger ones still fit");
        let mut st = Settings::default();
        st.icon_px = 64;
        assert_eq!(Settings::parse(&st.to_text()).icon_px, 64);
        if DESK_ICONS_SHOWN {
            assert_eq!(live.len(), disk.len() + 1, "the installer only on the CD");
            assert!(live.iter().all(|(r, _)| r.x >= 0 && r.right() < 200 && r.y >= menubar_h() && r.bottom() < 800 - BOTTOM));
        } else {
            assert!(live.is_empty() && disk.is_empty(), "nothing at the side: the program panel has them");
        }
    }

    /// The program panel: inside the screen on every size; ปักหมุด and the category cards inside
    /// its width; a category shows only its programs and a way back; a search only what it found;
    /// the bottom row has lock, log out and power; every program is in some category.
    #[test]
    fn the_program_panel_fits_the_screen() {
        for (w, h) in [(800, 600), (1280, 800), (1920, 1080), (1024, 768)] {
            let m = menu("", 0, None, w, h);
            assert!(m.panel.x >= 0 && m.panel.right() <= w && m.panel.y >= menubar_h(), "{w}x{h}: {:?}", m.panel);
            assert_eq!(m.panel.bottom(), dock(w, h, dock_apps(), 0).dock.y, "{w}x{h}: standing on the dock's top edge");
            assert!(m.items.iter().all(|(r, _)| r.x >= m.panel.x && r.right() <= m.panel.right()), "{w}x{h}");
            assert!(m.heads.iter().any(|(_, t)| t == "ปักหมุด") && m.heads.iter().any(|(_, t)| t == "ทั้งหมด"));
            for it in [MenuItem::Lock, MenuItem::Logout, MenuItem::Power] {
                assert!(m.items.iter().any(|(_, x)| *x == it));
            }
        }
        let m = menu("", 0, Some(3), 1280, 800);
        assert!(m.items.iter().any(|(_, x)| *x == MenuItem::Back));
        assert!(menu_apps(&m).iter().all(|&i| category(apps()[i].cmd) == 3));
        let f = menu("zzzz-nothing", 0, None, 1280, 800);
        assert!(menu_apps(&f).is_empty());
        // scrolled to its end, the last row is still inside the body
        let full = menu("", 0, None, 1280, 800);
        let end = menu("", (full.content_h - full.body.h).max(0), None, 1280, 800);
        assert!(end.items.iter().any(|(_, x)| matches!(x, MenuItem::Category(_))));
        assert_eq!((category("phai-notes"), category("phai-win run a"), category("weston-flower"), category("foot")), (1, 4, 5, 3));
    }

    #[test]
    fn tabs_stay_between_the_mark_and_the_drive() {
        for w in [640, 800, 1024, 1280, 1920, 2880, 3840] {
            let mb = menubar(w);
            for n in 0..40 {
                let t = tabs(w, n);
                assert!(t.len() <= n);
                if n > 0 && w >= 800 {
                    assert!(!t.is_empty(), "{w} {n}");
                }
                for (k, r) in t.iter().enumerate() {
                    assert!(r.x > mb.start.right() && r.right() < mb.drive.x, "{w} {n}: {r:?}");
                    assert!(r.w >= TAB_MIN && r.w <= TAB_MAX && r.y >= 0 && r.bottom() <= menubar_h());
                    if k > 0 {
                        assert!(t[k - 1].right() < r.x);
                    }
                }
            }
        }
        // a few windows get their full width, many share the room
        assert_eq!(tabs(1920, 3)[0].w, TAB_MAX);
        assert!(tabs(1280, 10).len() == 10 && tabs(1280, 10)[0].w < TAB_MAX);
    }

    #[test]
    fn a_programs_line_reads_as_windows_installed_apps() {
        assert_eq!(size_words(300), "1 KB");
        assert_eq!(size_words(820 * 1024), "820 KB");
        assert_eq!(size_words(1_258_291), "1.2 MB");
        assert_eq!(size_words(3_650_722_202), "3.4 GB");
        // 2026-12-05 12:00 in Thailand
        assert_eq!(day_words(1_796_446_800), "5 ธ.ค. 2569");
        assert_eq!(program_line("", "1.21.0", "codeberg.org", Some(1_796_446_800), Some(1_258_291)), "รุ่น 1.21.0 · codeberg.org · 5 ธ.ค. 2569 · 1.2 MB");
        assert_eq!(program_line("โปรแกรม Windows", "", "", Some(0), None), "โปรแกรม Windows");
        assert_eq!(program_line("", "", "", None, None), "");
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

    /// One button everywhere (the owner, 2026-12-06: "เปลี่ยน ทั้ง project ให้เป้นปุ่มเดียวกัน"): a
    /// button drawn by hand on a Desktop screen (the installer's ถัดไป) and a Studio form's button of
    /// class `primary`, on the same background, are the same pixels; one that cannot be pressed
    /// yet is the form's plain button.
    #[test]
    fn a_hand_made_button_is_a_form_s_button() {
        use phai_surface::{Control, Form, Kind, Live};
        let (w, h) = (200usize, 60usize);
        let r = Rect::new(20, 12, 144, 34);
        let ground: Vec<u32> = (0..w * h).map(|i| rgba(10, (30 + (i % w) / 4) as u8, 20, 255)).collect();
        let form_button = |class: &'static str| {
            let ctl = [Control { kind: Kind::Button, id: "go", text: "", bounds: [20, 12, 144, 34], anchor: 3, class, image: "", font_size: 0, bold: false, on_click: "" }];
            let form = Form { name: "T", title: "", size: [w as i32, h as i32], controls: &ctl };
            let mut c = Canvas::new(w, h);
            c.px.copy_from_slice(&ground);
            let mut look = crate::look(w, h);
            phai_surface::draw(&mut Surface { c: &mut c, look: &mut look }, &form, to_surface(Rect::new(0, 0, w as i32, h as i32)), &Live::default(), None);
            c.px
        };
        let hand = |primary: bool, on: bool| {
            let mut c = Canvas::new(w, h);
            c.px.copy_from_slice(&ground);
            let mut look = crate::look(w, h);
            push_button(&mut c, &mut look, r, "", primary, on);
            c.px
        };
        assert!(hand(true, true) == form_button("primary"), "ถัดไป is a primary button");
        assert!(hand(false, true) == form_button(""), "ย้อนกลับ is a plain button");
        assert!(hand(true, false) == form_button(""), "a button not ready is plain water");
        assert!(hand(true, true) != hand(false, true), "and the two differ");
    }

    /// Trying Phai from the CD (ลองใช้ก่อน), the program panel has the way back to installing;
    /// on an installed machine it does not.
    #[test]
    fn the_installer_is_in_the_panel_only_from_the_cd() {
        let setup = app_index("setup").expect("the installer is a program");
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
        // the lock screen asks for the password, as before
        let l = Login { locked: true, ..Default::default() };
        assert!(l.asks().contains("ล็อก"));
    }
}
