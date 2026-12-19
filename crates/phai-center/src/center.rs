//! Center: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in center_ui.rs, which Phai Studio writes from center.phf.
//!
//! โปรแกรมในเครื่อง: Phai's own programs on this machine, and how many of Alpine's packages are
//! under them. อัปเดต: Phai's update files (`.phu`, docs/update-format.md) on a flash drive or in
//! Downloads, each read and its signature checked against the machine's keys before it is offered;
//! installing one goes through phaid (`phai update FILE`), which asks for the owner when the
//! person is not. โปรแกรม Windows: the Windows programs the person installed (phai-win, blueprint
//! 2.9), each with its own icon and the size of its box; ถอนออก takes the whole box away
//! (`phai-win remove`), after asking.

use std::path::{Path, PathBuf};

use crate::center_ui::{clicked, CenterEvents, FORM};
use phai_ui::drawn::Program;
use phai_surface::{Control, Form, List, Live, Painter, Rect, Rgb, Row, Theme};

/// Phai's own programs: (file, Thai name, what it is), those with a window first. Every program
/// roles/*.list names is here (a test); ten of them only were until 2026-12-19.
pub const PROGRAMS: [(&str, &str, &str); 38] = [
    ("phai-display", "หน้าจอและหน้าต่าง", "หน้าจอ เดสก์ท็อป และหน้าเข้าสู่ระบบ"),
    ("phai-files", "ไฟล์ไผ่ · Phai Files", "เปิดและจัดการไฟล์"),
    ("phai-notes", "สมุดจดไผ่ · Phai Notes", "เขียนและแก้ข้อความ"),
    ("phai-view", "ดูรูปไผ่ · Phai Photos", "PNG และ JPEG อ่านเองจากสเปก"),
    ("phai-music", "เพลงไผ่ · Phai Music", "ฟังเพลงและเพลย์ลิสต์"),
    ("phai-player", "วิดีโอไผ่ · Phai Video", "ดูวิดีโอ"),
    ("phai-calc", "เครื่องคิดเลขไผ่ · Phai Calculator", "คิดเลข"),
    ("phai-font-manager", "ฟอนต์ไผ่ · Phai Fonts", "ดูตัวอย่าง ติดตั้ง และเอาฟอนต์ออก"),
    ("phai-help", "คู่มือไผ่ · Phai Guide", "ภาษาไทย อ่านได้ไม่ต้องมีเน็ต"),
    ("phai-center", "ศูนย์โปรแกรมไผ่ · Phai Software", "โปรแกรมในเครื่องและอัปเดต"),
    ("phai-users", "ผู้ใช้ไผ่ · Phai Users", "คนที่ใช้เครื่องนี้"),
    ("phai-keys", "กุญแจ SSH ไผ่ · Phai SSH Keys", "กุญแจสำหรับเข้าเครื่องอื่น"),
    ("phai-win", "โปรแกรม Windows", "ติดตั้งและถอนโปรแกรมของ Windows"),
    ("phai-roles", "บริการของเซิร์ฟเวอร์", "หน้าต่างจัดการของแต่ละบริการ"),
    ("phaid", "ตัวดูแลเครื่อง", "ทำงานที่ต้องใช้สิทธิ์ผู้ดูแล"),
    ("phai-smb", "แชร์ไฟล์", "โฟลเดอร์กลางของออฟฟิศ"),
    ("phai-print", "งานพิมพ์ไผ่ · Phai Print", "เครื่องพิมพ์"),
    ("phai-web", "เว็บเซิร์ฟเวอร์ไผ่ · Phai Web", "เว็บไซต์ของออฟฟิศ"),
    ("phs", "ภาษาไผ่ · PHS", "รันเว็บที่เขียนด้วยภาษาไผ่"),
    ("phai-sql-server", "ฐานข้อมูลไผ่ · Phai SQL", "เก็บข้อมูลของโปรแกรม"),
    ("phai-mail-server", "จดหมายไผ่ · Phai Mail", "กล่องเมลของออฟฟิศ"),
    ("phai-dns", "ชื่อเครื่องไผ่ · Phai DNS", "หาเครื่องด้วยชื่อ"),
    ("phai-dhcp", "แจกที่อยู่ไผ่ · Phai DHCP", "ที่อยู่ในเครือข่าย"),
    ("phai-vpn", "ทางเข้าออฟฟิศ · Phai VPN", "เข้าออฟฟิศจากข้างนอก"),
    ("phai-fw", "ไฟร์วอลล์ไผ่ · Phai Firewall", "กันคนนอกเข้าเครื่อง"),
    ("phai-ssh", "รีโมทคำสั่งไผ่ · Phai SSH", "เข้าใช้จากเครื่องอื่น"),
    ("phai-wifi", "Wi-Fi", "ต่อเครือข่ายไร้สาย"),
    ("phai-bluetooth", "บลูทูธ", "คีย์บอร์ด เมาส์ และหูฟัง"),
    ("phai-sound", "เสียงของระบบ", "เสียงตอนเข้าสู่ระบบและแจ้งเตือน"),
    ("phai-ntp", "นาฬิกาไผ่ · Phai Clock", "ตั้งเวลาให้ตรง"),
    ("phai-cron", "ตั้งเวลาไผ่ · Phai Schedule", "ทำงานตามเวลาที่ตั้ง"),
    ("phai-init", "ตัวเริ่มระบบ", "เปิดเครื่องและดูแลบริการ"),
    ("phai-rc", "คำสั่งคุมบริการ", "เปิด ปิด และดูบริการ"),
    ("phai-initramfs", "ชุดเริ่มเครื่อง", "สร้างส่วนที่ใช้ตอนเปิดเครื่อง"),
    ("phai-splash", "หน้าจอตอนเปิดเครื่อง", "บอกขั้นที่กำลังทำ"),
    ("phai-luks", "เข้ารหัสดิสก์", "กันคนอ่านดิสก์เมื่อเครื่องหาย"),
    ("phai-install", "ตัวติดตั้ง", "ลงระบบจากแผ่นลงดิสก์"),
    ("phai", "คำสั่งไผ่", "สถานะ สำรอง กู้คืน อัปเดต"),
];

/// Phai's programs in `dir`: PROGRAMS' that are there, in their order, then any other `phai*` file of
/// it by its own name (a newer update's). (file, name, what it is, size)
pub fn ours(dir: &Path) -> Vec<(String, String, String, u64)> {
    let size = |f: &str| std::fs::metadata(dir.join(f)).ok().filter(|m| m.is_file()).map(|m| m.len());
    let mut v: Vec<_> = PROGRAMS.iter().filter_map(|(f, th, what)| Some((f.to_string(), th.to_string(), what.to_string(), size(f)?))).collect();
    let mut more: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().take(4096).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("phai") && !PROGRAMS.iter().any(|p| p.0 == n)).collect();
    more.sort();
    v.extend(more.into_iter().filter_map(|n| size(&n).map(|s| (n.clone(), n, "โปรแกรมของไผ่".into(), s))));
    v
}

/// One Windows program the person installed (an `ID.app` file of phai-win).
#[derive(Debug, Clone, PartialEq)]
pub struct WinApp {
    pub id: String,
    pub name: String,
    pub boxed: String,
    pub icon: Option<String>,
    /// The box's size in bytes.
    pub size: u64,
}

/// phai-win's app list and boxes, under the person's home (crates/phai-win: APPS, BOXES).
pub const WIN_APPS: &str = ".local/share/phai-win/apps";
pub const WIN_BOXES: &str = ".local/share/phai-win/boxes";

/// The bytes of the files under `dir`, links not followed (a Wine box links Z: to /).
pub fn size_of(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten()
        .map(|e| match e.path().symlink_metadata() {
            Ok(m) if m.is_dir() => size_of(&e.path()),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        })
        .sum()
}

/// The Windows programs installed under `home`, by name.
pub fn windows_apps(home: &Path) -> Vec<WinApp> {
    let Ok(rd) = std::fs::read_dir(home.join(WIN_APPS)) else { return Vec::new() };
    let mut v: Vec<WinApp> = rd
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().strip_suffix(".app")?.to_string();
            let text = std::fs::read_to_string(e.path()).ok()?;
            let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).map(|v| v.trim().to_string());
            let boxed = get("box")?;
            let size = size_of(&home.join(WIN_BOXES).join(&boxed));
            Some(WinApp { id, name: get("name")?, boxed, icon: get("icon").filter(|i| !i.is_empty()), size })
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// A size as a person reads it.
pub fn size_words(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

/// One update file found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub file: PathBuf,
    /// Its product and version when it reads and its signature is good; why not otherwise.
    pub read: Result<(String, String), String>,
}

pub struct Center {
    live: Live,
    pub page: usize,
    /// The release file's words: (pretty name, version, product).
    pub system: (String, String, String),
    pub found: Vec<Found>,
    pub looked: bool,
    pub said: String,
    /// The Windows programs' page: the programs, and the one chosen in its list (Studio's list
    /// `winlist`: it draws the rows and takes clicks, ↑ ↓ Home End and the wheel itself).
    pub windows: Vec<WinApp>,
    pub chosen: Option<usize>,
}

/// `KEY="value"` lines of /etc/phai-release.
pub fn release(text: &str) -> (String, String, String) {
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).map(|v| v.trim_matches('"').to_string()).unwrap_or_default();
    (get("PRETTY_NAME"), get("VERSION_ID"), get("VARIANT_ID"))
}

/// Where update files may be: each flash drive (/media/*), /mnt, the person's ดาวน์โหลด and
/// Downloads, one level down.
pub fn places() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    for root in ["/media", "/run/media"] {
        if let Ok(d) = std::fs::read_dir(root) {
            v.extend(d.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
    }
    v.push(PathBuf::from("/mnt"));
    if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
        v.push(h.join("ดาวน์โหลด"));
        v.push(h.join("Downloads"));
    }
    v
}

/// The `.phu` files in `dirs`, each read with the trusted `keys`.
pub fn look(dirs: &[PathBuf], keys: &[[u8; 32]]) -> Vec<Found> {
    let mut out = Vec::new();
    for d in dirs {
        let Ok(entries) = std::fs::read_dir(d) else { continue };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("phu"))).collect();
        files.sort();
        for f in files {
            let read = std::fs::read(&f).map_err(|e| e.to_string()).and_then(|b| phai_update::read(&b, keys).map(|u| (u.manifest.product, u.manifest.version)).map_err(|e| format!("{e:?}")));
            out.push(Found { file: f, read });
        }
    }
    out
}

impl Center {
    pub fn new(release_text: &str) -> Center {
        let mut c = Center { live: Live { css: crate::center_ui::sheet(), ..Live::default() }, page: 0, system: release(release_text), found: Vec::new(), looked: false, said: String::new(), windows: Vec::new(), chosen: None };
        c.show(0);
        c
    }

    pub fn show(&mut self, page: usize) {
        self.page = page;
        let id = ["installed", "updates", "windows"][page];
        if page == 2 {
            self.load_windows();
        }
        if page == 0 {
            let alpine = std::fs::read_to_string("/lib/apk/db/installed").map(|t| t.lines().filter(|l| l.starts_with("P:")).count()).unwrap_or(0);
            let mut here = ours(Path::new("/usr/local/bin"));
            if here.is_empty() && !cfg!(unix) {
                // the picture drawn on Windows: all of them
                here = PROGRAMS.iter().map(|(f, th, what)| (f.to_string(), th.to_string(), what.to_string(), 0)).collect();
            }
            self.set_ours(here, alpine);
        }
        self.live.check_nav(&FORM, id);
        self.live.set_text("title", FORM.get(id).map(|c| c.text).unwrap_or(""));
        self.buttons();
    }

    /// An update that may be installed: good, this machine's product, newer.
    pub fn ready(&self) -> Option<&Found> {
        self.found.iter().find(|f| matches!(&f.read, Ok((p, v)) if *p == self.system.2 && phai_update::compare_versions(v, &self.system.1).is_gt()))
    }

    /// โปรแกรมในเครื่อง: the system, each of Phai's programs by its name and its file's, then how many
    /// of Alpine's packages are under them.
    pub fn set_ours(&mut self, here: Vec<(String, String, String, u64)>, alpine: usize) {
        let mut rows = vec![Row::new("system", self.system.0.as_str()).more(format!("โปรแกรมของไผ่ {} ตัว", here.len())).icon("ok")];
        rows.extend(here.iter().map(|(file, th, what, size)| {
            let size = if *size == 0 { String::new() } else { format!(" · {:.1} MB", *size as f64 / 1_048_576.0) };
            Row::new(file.as_str(), th.as_str()).more(format!("{file} · {what}{size}")).icon("window")
        }));
        if alpine > 0 {
            rows.push(Row::new("alpine", "ซอฟต์แวร์ของ Alpine").more(format!("{alpine} แพ็กเกจ ซอฟต์แวร์ฟรีที่อยู่ใต้โปรแกรมของไผ่")).icon("install"));
        }
        self.live.lists.insert("ours".into(), List::new(rows));
    }

    /// The Windows programs read again (after one is removed, or when the page opens).
    pub fn load_windows(&mut self) {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let apps = windows_apps(&home);
        self.set_windows(apps);
    }

    /// The list's rows: each program's own icon, its name, its box and size.
    pub fn set_windows(&mut self, apps: Vec<WinApp>) {
        self.windows = apps;
        self.chosen = self.chosen.filter(|i| *i < self.windows.len());
        let rows = self
            .windows
            .iter()
            .map(|a| {
                let row = Row::new(a.id.as_str(), a.name.as_str()).more(format!("โปรแกรมของ Windows · กล่อง {} · {}", a.boxed, size_words(a.size)));
                match a.icon.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| phai_image::decode(&b).ok()) {
                    Some(img) => row.picture(img.width, img.height, img.rgba),
                    None => row.icon("window"),
                }
            })
            .collect();
        let mut list = List::new(rows);
        list.chosen = self.chosen;
        self.live.lists.insert("winlist".into(), list);
        self.buttons();
    }

    fn buttons(&mut self) {
        let on_updates = self.page == 1;
        let on_windows = self.page == 2;
        for (id, show) in [("find", on_updates), ("install", on_updates && self.ready().is_some()), ("remove", on_windows && self.chosen.is_some()), ("winlist", on_windows && !self.windows.is_empty()), ("ours", self.page == 0)] {
            if show {
                self.live.hidden.remove(id);
            } else {
                self.live.hidden.insert(id.to_string());
            }
        }
    }

    pub fn find_now(&mut self, dirs: &[PathBuf], keys: &[[u8; 32]]) {
        self.found = look(dirs, keys);
        self.looked = true;
        self.said.clear();
        self.buttons();
    }
}

impl CenterEvents for Center {
    fn page(&mut self, sender: &Control) {
        self.said.clear();
        self.show(match sender.id {
            "updates" => 1,
            "windows" => 2,
            _ => 0,
        });
    }

    /// ถอนออก: asks first (the whole box goes: the program, its settings, what it kept inside).
    fn remove(&mut self, _sender: &Control) {
        let Some(a) = self.chosen.and_then(|i| self.windows.get(i)) else { return };
        let msg = format!("{} และทุกอย่างในกล่องของมัน ({}) จะถูกลบทั้งหมด เอกสารที่เก็บไว้ในโฟลเดอร์ของคุณยังอยู่ครบ", a.name, size_words(a.size));
        self.live.dialog = Some(phai_surface::Dialog::confirm("ถอนโปรแกรมออก", &msg, "ยกเลิก", "ถอนออก"));
    }

    fn find(&mut self, _sender: &Control) {
        let keys = phai_update::trusted_keys(Path::new(phai_update::KEYS_DIR));
        self.find_now(&places(), &keys);
    }

    fn install(&mut self, _sender: &Control) {
        let Some(f) = self.ready().map(|f| f.file.clone()) else { return };
        // phaid installs it (backup first, as the Server does); its socket is root's
        self.said = match std::process::Command::new("phai").arg("update").arg(&f).output() {
            Ok(o) if o.status.success() => "ติดตั้งแล้ว เริ่มเครื่องใหม่เพื่อใช้รุ่นใหม่".into(),
            Ok(_) | Err(_) => format!("ต้องใช้สิทธิ์เจ้าของเครื่อง: เปิด เทอร์มินัลผู้ดูแล แล้วพิมพ์  phai update {}", f.display()),
        };
    }
}

impl Program for Center {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }

    fn dialog(&mut self, id: &str, _typed: Option<String>) {
        if id != "ok" {
            return;
        }
        let Some(a) = self.chosen.and_then(|i| self.windows.get(i)).cloned() else { return };
        // phai-win takes the box away (it ends the program's processes first)
        self.said = match std::process::Command::new("phai-win").args(["remove", &a.id]).output() {
            Ok(o) if o.status.success() => format!("ถอน {} ออกแล้ว ทั้งกล่อง ไม่เหลือไฟล์ค้าง", a.name),
            Ok(o) => format!("ถอน {} ไม่สำเร็จ: {}", a.name, String::from_utf8_lossy(&o.stderr).trim()),
            Err(e) => format!("ถอน {} ไม่สำเร็จ: {e}", a.name),
        };
        self.chosen = None;
        self.load_windows();
    }

    /// A program chosen in the list (a click, or ↑ ↓ Home End).
    fn chose(&mut self, id: &str, index: usize) {
        if id == "winlist" {
            self.chosen = Some(index);
            self.said.clear();
            self.buttons();
        }
    }

    /// On the Windows programs' page, Delete is ถอนออก (the list's own keys choose).
    fn key(&mut self, k: phai_ui::drawn::Key) {
        if self.page == 2 && k == phai_ui::drawn::Key::Delete && self.chosen.is_some() {
            if let Some(c) = FORM.get("remove") {
                CenterEvents::remove(self, c);
            }
        }
    }

    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        let Some(r) = FORM.rect(area, "page") else { return };
        // the person's look: on a light window pale words cannot be read (the owner's Dell, 2026-12-19)
        let t = phai_surface::look::theme(self.live.theme);
        let warn = amber(&t);
        if self.page == 2 {
            self.paint_windows(p, r);
            return;
        }
        let mut y = r.y + 18;
        let row = |p: &mut dyn Painter, y: i32, a: &str, b: &str, ok: bool| {
            p.text(a, 14.0, r.x, y, t.text, false);
            p.text(b, 13.0, r.x + 200, y, if ok { t.dim } else { warn }, false);
        };
        if self.page == 0 {
            return; // the list `ours` has it all
        }
        row(p, y, "รุ่นที่ใช้อยู่", &self.system.0, true);
        y += 40;
        if !self.looked {
            p.text("เสียบแฟลชไดรฟ์ที่มีไฟล์อัปเดต (.phu) หรือวางไว้ในดาวน์โหลด แล้วกด หาอัปเดต", 14.0, r.x, y, t.dim, false);
            return;
        }
        if self.found.is_empty() {
            p.text("ไม่พบไฟล์อัปเดต (.phu) ในแฟลชไดรฟ์หรือดาวน์โหลด", 14.0, r.x, y, t.dim, false);
        }
        for f in &self.found {
            let name = f.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (says, ok) = match &f.read {
                Ok((prod, v)) if *prod != self.system.2 => (format!("ของ{} ไม่ใช่ของเครื่องนี้", match prod.as_str() { "Server" | "server" => "เซิร์ฟเวอร์ไผ่".to_string(), "Desktop" | "desktop" => "เดสก์ท็อปไผ่".to_string(), p => format!(" Phai {p}") }), false),
                Ok((_, v2)) if !phai_update::compare_versions(v2, &self.system.1).is_gt() => (format!("รุ่น {v2} ไม่ใหม่กว่าที่ใช้อยู่"), false),
                Ok((_, v2)) => (format!("รุ่น {v2} · ลายเซ็นถูกต้อง พร้อมติดตั้ง"), true),
                Err(e) => (format!("ใช้ไม่ได้: {e}"), false),
            };
            p.text(&name, 14.0, r.x, y, if ok { t.accent } else { t.text }, ok);
            p.text(&says, 13.0, r.x, y + 20, if ok { t.dim } else { warn }, false);
            y += 48;
        }
        if !self.said.is_empty() {
            let lines = phai_surface::edit::wrap(p, &self.said, 13.0, r.w as f32);
            for (s, e) in lines {
                p.text(&self.said[s..e], 13.0, r.x, y + 8, warn, false);
                y += 22;
            }
        }
    }
}

/// A word of warning: amber on a dark window, a brown deep enough to read on a light one.
fn amber(t: &Theme) -> Rgb {
    let sum = |c: Rgb| c.0 as u32 + c.1 as u32 + c.2 as u32;
    if sum(t.window) > sum(t.text) { (138, 78, 0) } else { (251, 205, 120) }
}

impl Center {
    /// The page around the list: what to do when there is nothing, and what was just done.
    fn paint_windows(&mut self, p: &mut dyn Painter, r: Rect) {
        let t = phai_surface::look::theme(self.live.theme);
        if self.windows.is_empty() {
            p.text("ยังไม่มีโปรแกรมของ Windows ในเครื่อง", 14.0, r.x, r.y + 18, t.text, false);
            p.text("ดับเบิลคลิกไฟล์ .exe หรือ .msi แล้วกด ติดตั้ง โปรแกรมจะมาอยู่ที่นี่", 13.0, r.x, r.y + 44, t.dim, false);
        }
        if !self.said.is_empty() {
            p.text(&self.said, 13.0, r.x, r.y + r.h - 12, t.accent, false);
        } else if self.chosen.is_none() && !self.windows.is_empty() {
            p.text("เลือกโปรแกรมที่จะถอนออก", 13.0, r.x, r.y + r.h - 12, t.dim, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_and_the_buttons() {
        let c = Center::new("NAME=\"Phai Desktop\"\nVERSION_ID=0.1.0\nPRETTY_NAME=\"Phai Desktop 0.1.0\"\nVARIANT_ID=desktop\n");
        assert_eq!(c.system, ("Phai Desktop 0.1.0".into(), "0.1.0".into(), "desktop".into()));
        assert!(c.live().hidden.contains("find") && c.live().hidden.contains("install"), "the installed page has neither");
        let mut c = c;
        Program::clicked(&mut c, FORM.get("updates").unwrap());
        assert!(!c.live().hidden.contains("find") && c.live().hidden.contains("install"), "find, and nothing to install yet");
    }

    /// Every program of Phai's that the two editions install has its name here, and the page lists the
    /// ones on the machine, a file it does not know by its own name, nothing that is not Phai's.
    #[test]
    fn all_of_phais_programs_are_listed() {
        for l in [include_str!("../../../roles/common.list"), include_str!("../../../roles/server.list"), include_str!("../../../roles/desktop.list")].iter().flat_map(|t| t.lines()) {
            if let Some(p) = l.strip_prefix("/usr/local/bin/") {
                assert!(PROGRAMS.iter().any(|k| k.0 == p), "{p} has no name in the software centre");
            }
        }
        let dir = std::env::temp_dir().join(format!("phai-center-ours-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("phai-folder")).unwrap();
        for f in ["phai-wifi", "phai-files", "phai-newer", "wine"] {
            std::fs::write(dir.join(f), [0u8; 10]).unwrap();
        }
        let v = ours(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["phai-files", "phai-wifi", "phai-newer"]);
        let mut c = Center::new("PRETTY_NAME=\"Phai Server 1.0.0\"\n");
        c.set_ours(v, 420);
        let rows = &c.live().lists["ours"].rows;
        assert_eq!(rows.len(), 5);
        assert!(rows[0].more.contains("3 ตัว") && rows[1].more.starts_with("phai-files · ") && rows[4].more.starts_with("420 "));
        assert!(!c.live().hidden.contains("ours"));
        c.show(1);
        assert!(c.live().hidden.contains("ours"));
    }

    /// The Windows programs' page: the list from phai-win's files with each box's size (Z: not
    /// followed), a row clicked chooses one and shows ถอนออก, which asks before anything goes.
    #[test]
    fn windows_programs_are_listed_and_removal_asks_first() {
        let home = std::env::temp_dir().join(format!("phai-center-win-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(WIN_APPS)).unwrap();
        std::fs::create_dir_all(home.join(WIN_BOXES).join("7-zip/wine/drive_c")).unwrap();
        std::fs::write(home.join(WIN_BOXES).join("7-zip/wine/drive_c/7z.exe"), vec![0u8; 3000]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/", home.join(WIN_BOXES).join("7-zip/wine/z:")).unwrap();
        std::fs::write(home.join(WIN_APPS).join("7-zip.app"), "name=7-Zip File Manager\nbox=7-zip\nexe=C:\\x.lnk\n").unwrap();
        std::fs::write(home.join(WIN_APPS).join("putty.app"), "name=PuTTY\nbox=putty\nexe=/p/putty.exe\nicon=/nowhere.png\n").unwrap();
        let v = windows_apps(&home);
        assert_eq!(v.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["7-Zip File Manager", "PuTTY"]);
        assert_eq!(v[0].size, 3000, "the box's files, the link to / not followed");
        assert_eq!(v[1].icon.as_deref(), Some("/nowhere.png"));
        let mut c = Center::new("VERSION_ID=0.1.0\n");
        c.page = 2;
        c.set_windows(v);
        assert_eq!(c.live().lists["winlist"].rows.len(), 2);
        assert_eq!(c.live().lists["winlist"].rows[1].more, "โปรแกรมของ Windows · กล่อง putty · 0 MB");
        assert!(c.live().hidden.contains("remove"), "nothing chosen yet");
        assert!(!c.live().hidden.contains("winlist"));
        // a click on the second row of Studio's list (through phai-app, as a person's)
        let r = FORM.rect(Rect::new(0, 0, 760, 520), "winlist").unwrap();
        let row_h = phai_surface::list::row_height(&c.live().lists["winlist"]);
        phai_ui::drawn::click(&mut c, r.x + 50, r.y + row_h + row_h / 2);
        assert_eq!(c.chosen, Some(1));
        assert!(!c.live().hidden.contains("remove"));
        Program::clicked(&mut c, FORM.get("remove").unwrap());
        let d = c.live().dialog.as_ref().expect("asks first");
        assert!(d.message.contains("PuTTY"), "{}", d.message);
        assert_eq!(size_words(3 * 1_048_576), "3 MB");
        // the keyboard does the same: ↑ chooses the first, Delete asks
        c.live_mut().dialog = None;
        phai_ui::drawn::key(&mut c, phai_ui::drawn::Key::Up, None);
        assert_eq!(c.chosen, Some(0));
        phai_ui::drawn::key(&mut c, phai_ui::drawn::Key::Delete, None);
        assert!(c.live().dialog.as_ref().is_some_and(|d| d.message.contains("7-Zip")));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Update files are read and checked: a good newer one is offered; a changed one is refused.
    #[test]
    fn updates_are_checked_before_they_are_offered() {
        let dir = std::env::temp_dir().join(format!("phai-center-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let seed = [7u8; 32];
        let key = phai_crypto::ed25519::public_key(&seed);
        let good = phai_update::make(&seed, "desktop", "0.2.0", Some("0.1.0"), "2026-12-04", &[("usr/local/bin/phai-calc".into(), 0o755, b"new".to_vec())]).unwrap();
        std::fs::write(dir.join("phai-update-desktop-0.2.0.phu"), &good).unwrap();
        let mut bad = good.clone();
        let n = bad.len() / 2;
        bad[n] ^= 1;
        std::fs::write(dir.join("one-bit.phu"), &bad).unwrap();
        std::fs::write(dir.join("note.txt"), "not an update").unwrap();
        let mut c = Center::new("VERSION_ID=0.1.0\nPRETTY_NAME=\"Phai Desktop 0.1.0\"\nVARIANT_ID=desktop\n");
        c.show(1);
        c.find_now(&[dir.clone()], &[key]);
        assert_eq!(c.found.len(), 2, "only .phu files");
        assert!(c.found.iter().any(|f| f.read.is_err()), "the changed one is refused");
        assert_eq!(c.ready().map(|f| f.file.file_name().unwrap().to_string_lossy().into_owned()), Some("phai-update-desktop-0.2.0.phu".into()));
        assert!(!c.live().hidden.contains("install"), "offered");
        // the same file for a machine already at 0.2.0: nothing to offer
        let mut newer = Center::new("VERSION_ID=0.2.0\nVARIANT_ID=desktop\n");
        newer.find_now(&[dir.clone()], &[key]);
        assert!(newer.ready().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
