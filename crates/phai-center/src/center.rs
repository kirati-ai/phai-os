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
use crate::updates::{self, day, offer, trouble, At, Found, Job, Offer, Said, Work};
use phai_update::web::Trouble;
use phai_update::Doing;
use phai_ui::drawn::Program;
use phai_sys::own::{files_of, LISTS};
use phai_surface::{Column, Control, Form, List, ListHit, Live, Painter, Rect, Row, View};

/// Phai's own programs: (file, Thai name, what it is), those with a window first. Every program
/// roles/*.list names is here (a test); ten of them only were until 2026-12-19.
pub const PROGRAMS: [(&str, &str, &str); 50] = [
    ("phai-display", "หน้าจอไผ่ · Phai Display", "วาดทุกอย่างที่เห็นบนจอ: หน้าต่าง แถบล่าง และหน้าเข้าเครื่อง"),
    ("phai-files", "ไฟล์ไผ่ · Phai Files", "เปิดดู คัดลอก ย้าย และจัดไฟล์กับโฟลเดอร์"),
    ("phai-notes", "สมุดจดไผ่ · Phai Notes", "จดข้อความสั้นๆ และเปิดไฟล์ตัวหนังสือ"),
    ("phai-view", "ดูรูปไผ่ · Phai Photos", "ดูรูปถ่าย"),
    ("phai-music", "เพลงไผ่ · Phai Music", "ฟังเพลง และจัดรายการเพลง"),
    ("phai-player", "วิดีโอไผ่ · Phai Video", "ดูหนัง ดูคลิป"),
    ("phai-calc", "เครื่องคิดเลขไผ่ · Phai Calculator", "คิดเลข"),
    ("phai-font-manager", "ฟอนต์ไผ่ · Phai Fonts", "ดู เพิ่ม และเอาแบบตัวหนังสือออก"),
    ("phai-help", "คู่มือไผ่ · Phai Guide", "สอนใช้เครื่องทีละเรื่อง อ่านได้ไม่ต้องมีเน็ต"),
    ("phai-center", "ศูนย์โปรแกรมไผ่ · Phai Software", "หน้าที่เปิดอยู่นี้: ดูว่าเครื่องมีอะไร และลงรุ่นใหม่"),
    ("phai-universal", "ป่าไผ่ · Phai Universal", "โปรแกรมจากทุกค่าย อยู่ในป่าเดียวกัน"),
    ("phai-users", "ผู้ใช้ไผ่ · Phai Users", "เพิ่มคนใช้เครื่อง และเปลี่ยนรหัสผ่าน"),
    ("phai-security-window", "หนามไผ่ · Phai Security", "ดูว่าใครทำอะไรกับไฟล์ไหน และกันโปรแกรมแอบส่งไฟล์ออก"),
    ("phai-keys", "กุญแจ SSH ไผ่ · Phai SSH Keys", "กุญแจสำหรับเข้าไปสั่งเครื่องอื่น แทนรหัสผ่าน"),
    ("phai-studio", "สตูดิโอไผ่ · Phai Studio", "ออกแบบหน้าจอ เขียน และสร้างโปรแกรม"),
    ("phai-dbstudio", "สตูดิโอฐานข้อมูลไผ่ · Phai DB Studio", "สร้างตาราง และดูข้อมูลในฐานข้อมูล"),
    ("phai-desk", "รีโมทไผ่ · Phai Desk", "ดูจอและใช้เครื่องอื่นจากที่ไกลๆ ด้วย ID และรหัส"),
    // on no CD yet (roles/common.list): named for when it comes
    ("phai-browser", "เบราว์เซอร์ไผ่ · Phai Browser", "ดูเว็บ"),
    ("phai-win", "โปรแกรม Windows ไผ่ · Phai Windows Apps", "ติดตั้งและถอนโปรแกรมของ Windows"),
    ("phai-roles", "บริการเซิร์ฟเวอร์ไผ่ · Phai Server Roles", "ตั้งค่าเครือข่าย และหน้าต่างจัดการของแต่ละบริการ"),
    ("phaid", "ตัวดูแลเครื่องไผ่ · Phai Daemon", "ทำงานที่ต้องใช้สิทธิ์ผู้ดูแลแทนโปรแกรมอื่น หลังถามรหัสแล้ว"),
    ("phai-smb", "แชร์ไฟล์ไผ่ · Phai File Sharing", "โฟลเดอร์กลางของออฟฟิศ"),
    ("phai-print", "งานพิมพ์ไผ่ · Phai Print", "ใช้เครื่องพิมพ์ร่วมกันทั้งออฟฟิศ"),
    ("phai-web", "เว็บเซิร์ฟเวอร์ไผ่ · Phai Web", "เปิดเว็บไซต์ของตัวเอง"),
    ("phs", "ภาษาไผ่ · PHS", "รันเว็บที่เขียนด้วยภาษาไผ่"),
    // Rust's cargo with the crates kept on the machine: on the CDs of 2026-12-19 to 23, on the machines they installed
    ("cargo", "cargo ของ Rust · Rust's cargo", "สร้างโปรแกรมและเว็บได้โดยไม่ต้องมีเน็ต"),
    ("phai-sql-server", "ฐานข้อมูลไผ่ · Phai SQL", "ที่เก็บข้อมูลของโปรแกรมบัญชี ขายของ และอื่นๆ"),
    ("phai-mail-server", "จดหมายไผ่ · Phai Mail", "อีเมลเป็นชื่อของออฟฟิศเอง"),
    ("phai-desk-relay", "ศูนย์รีโมทไผ่ · Phai Desk Centre", "ช่างดูแลเครื่องในออฟฟิศด้วยเลข ID"),
    ("phai-dns", "ชื่อเครื่องไผ่ · Phai DNS", "เรียกเครื่องในออฟฟิศด้วยชื่อ แทนการจำตัวเลข"),
    ("phai-dhcp", "แจกที่อยู่ไผ่ · Phai DHCP", "ให้เครื่องที่เสียบสายหรือต่อ Wi-Fi ใช้เน็ตได้เลย"),
    ("phai-vpn", "ทางเข้าออฟฟิศ · Phai VPN", "ทำงานจากบ้านเหมือนนั่งอยู่ออฟฟิศ"),
    ("phai-fw", "ไฟร์วอลล์ไผ่ · Phai Firewall", "กันคนนอกเข้าเครื่อง"),
    ("phai-ssh", "รีโมทคำสั่งไผ่ · Phai SSH", "ให้ช่างเข้ามาดูแลเครื่องนี้จากอีกเครื่อง"),
    ("phai-wifi", "ไวไฟไผ่ · Phai Wi-Fi", "ต่อเครือข่ายไร้สาย"),
    ("phai-bluetooth", "บลูทูธไผ่ · Phai Bluetooth", "ต่อคีย์บอร์ด เมาส์ และหูฟังแบบไม่มีสาย"),
    ("phai-sound", "เสียงของระบบไผ่ · Phai Sounds", "เสียงตอนเข้าสู่ระบบและแจ้งเตือน"),
    ("phai-ntp", "นาฬิกาไผ่ · Phai Clock", "ให้นาฬิกาของเครื่องตรงอยู่เสมอ"),
    ("phai-update", "ตัวติดตั้งอัปเดตไผ่ · Phai Update", "ตรวจลายเซ็น สำรองข้อมูล แล้วติดตั้งรุ่นใหม่"),
    ("phai-cron", "ตั้งเวลาไผ่ · Phai Schedule", "สั่งให้เครื่องทำงานเองตามเวลา"),
    ("phai-init", "ตัวเริ่มระบบไผ่ · Phai Init", "ตัวแรกที่ทำงานเมื่อเปิดเครื่อง เริ่มบริการทุกตัว และเริ่มใหม่ให้ถ้าตัวไหนล้ม"),
    ("phai-rc", "คำสั่งคุมบริการไผ่ · Phai Services", "คำสั่งสำหรับช่าง: เปิด ปิด และดูบริการ"),
    ("phai-initramfs", "ชุดเริ่มเครื่องไผ่ · Phai Initramfs", "เตรียมไฟล์ชุดแรกที่เครื่องอ่านตอนเปิด"),
    ("phai-splash", "หน้าจอเปิดเครื่องไผ่ · Phai Splash", "ภาพตอนเปิดเครื่อง บอกว่ากำลังทำอะไรอยู่"),
    ("phai-luks", "เข้ารหัสดิสก์ไผ่ · Phai Disk Encryption", "ล็อกข้อมูลในดิสก์ เครื่องหายก็อ่านไม่ได้"),
    ("phai-install", "ตัวติดตั้งไผ่ · Phai Setup", "ลงระบบจากแผ่นลงเครื่อง"),
    ("phai-security", "ตัววางกฎหนามไผ่ · Phai Security Rules", "วางกฎของหนามไผ่ให้เคอร์เนล หลังถามรหัสจากมือถือแล้ว"),
    ("phai-stickfs", "เปิดแท่ง USB ไผ่ · Phai USB Files", "ให้เห็นไฟล์ในแท่ง USB และการ์ดความจำที่เสียบเข้ามา"),
    ("phai-tools", "คำสั่งพื้นฐานไผ่ · Phai Tools", "คำสั่งสำหรับช่าง: คัดลอก ย้าย ค้นหา ในเทอร์มินัล"),
    ("phai", "คำสั่งไผ่ · Phai Command", "คำสั่งสำหรับช่าง: ดูสถานะ สำรอง กู้คืน อัปเดต"),
];

/// What opens a program's window: (its file, the desktop's name for it), as phai-display knows its
/// programs (`shell::SERVER_APPS`, `APPS`, a desktop entry by its id). A program not here has no window.
const OPENS: [(&str, &str); 18] = [
    ("phai-display", "settings"),
    ("phai-files", "phai-files"),
    ("phai-notes", "phai-notes"),
    ("phai-view", "phai-view"),
    ("phai-music", "phai-music"),
    ("phai-player", "phai-player"),
    ("phai-calc", "phai-calc"),
    ("phai-font-manager", "phai-font-manager"),
    ("phai-help", "phai-help"),
    ("phai-universal", "phai-universal"),
    ("phai-users", "users"),
    ("phai-security-window", "phai-security-window"),
    ("phai-studio", "app phai-studio"),
    ("phai-dbstudio", "app phai-dbstudio"),
    ("phai-desk", "app phai-desk"),
    ("phai-browser", "app phai-browser"),
    ("phai-sound", "settings"),
    ("phai-bluetooth", "settings"),
];

/// On the Server, the services' own windows (phai-roles).
const SERVER_OPENS: [(&str, &str); 16] = [
    ("phai-roles", "server-manager"),
    ("phaid", "server-manager"),
    ("phai-smb", "server-manager"),
    ("phai-keys", "admin-keys"),
    ("phai-print", "phai-roles print"),
    ("phai-web", "phai-roles web"),
    ("phai-sql-server", "phai-roles sql"),
    ("phai-mail-server", "phai-roles mail"),
    ("phai-desk-relay", "phai-roles desk"),
    ("phai-dns", "phai-roles dns"),
    ("phai-dhcp", "phai-roles dhcp"),
    ("phai-vpn", "phai-roles vpn"),
    ("phai-fw", "phai-roles fw"),
    ("phai-ssh", "phai-roles ssh"),
    ("phai-ntp", "phai-roles time"),
    ("phai-cron", "phai-roles cron"),
];

/// What to ask the desktop to open for the program `file` on this edition; None: it has no window.
pub fn opens(file: &str, server: bool) -> Option<&'static str> {
    let own: &[(&str, &'static str)] = if server { &SERVER_OPENS } else { &[("phai-keys", "phai-keys"), ("phai-roles", "phai-roles net")] };
    own.iter().chain(OPENS.iter()).find(|(f, _)| *f == file).map(|(_, cmd)| *cmd)
}

/// The page's groups, each under its heading: what a person opens and uses, the services a Server has, and what
/// works behind without being opened (the owner, 2027-01-01, looking at one long list: "โปรแกรมในเครื่องน่ะ มันมีเพื่ออะไร").
pub const GROUPS: [&str; 3] = ["โปรแกรมที่เปิดใช้", "บริการของเซิร์ฟเวอร์", "ส่วนที่ทำงานอยู่ข้างหลัง"];

/// Which of [`GROUPS`] the program `file` is in on this edition.
pub fn group(file: &str, server: bool) -> usize {
    match file {
        "phai-display" | "phai-sound" | "phai-bluetooth" | "phaid" => 2,
        "phai-center" | "phai-keys" | "phai-win" => 0,
        _ if server && SERVER_OPENS.iter().any(|(f, _)| *f == file) => 1,
        _ if opens(file, server).is_some() => 0,
        _ => 2,
    }
}

/// The bytes of a file or of everything under a folder (links not followed).
fn bytes(p: &Path) -> u64 {
    match p.symlink_metadata() {
        Ok(m) if m.is_dir() => size_of(p),
        Ok(m) if m.is_file() => m.len(),
        _ => 0,
    }
}

/// Phai's programs on the machine under `root` (`/` on the machine): PROGRAMS' whose file is in
/// /usr/local/bin, in their order, then any other `phai*` file there by its own name (a newer update's).
/// (file, name, what it is, size): the size of all its installed files (Phai Studio's /opt/phai-studio too).
pub fn ours(root: &Path) -> Vec<(String, String, String, u64)> {
    let dir = root.join("usr/local/bin");
    let at = |p: &str| root.join(p.trim_start_matches('/'));
    let here = |f: &str| std::fs::metadata(dir.join(f)).is_ok_and(|m| m.is_file());
    let size = |f: &str| files_of(f).iter().map(|p| bytes(&at(p))).sum::<u64>();
    let mut v: Vec<_> = PROGRAMS.iter().filter(|(f, _, _)| here(f)).map(|(f, th, what)| (f.to_string(), th.to_string(), what.to_string(), size(f))).collect();
    let mut more: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().take(4096).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("phai") && !PROGRAMS.iter().any(|p| p.0 == n) && here(n)).collect();
    more.sort();
    v.extend(more.into_iter().map(|n| (n.clone(), n.clone(), "โปรแกรมของไผ่".into(), size(&n))));
    v
}

/// The programs an edition's CD installs (roles/common.list and the edition's list name their
/// /usr/local/bin file), in PROGRAMS' order, sized 0 (not on this machine): the page as that
/// edition shows it, for pictures drawn on another machine (`phai-center --picture OUT --edition`).
/// Both editions run this one program and this one form; only what is installed differs.
pub fn edition_programs(edition: &str) -> Vec<(String, String, String, u64)> {
    let own = if edition == "server" { LISTS[1] } else { LISTS[2] };
    let named = |f: &str| [LISTS[0], own].iter().flat_map(|t| t.lines()).map(str::trim).any(|l| l == format!("/usr/local/bin/{f}"));
    PROGRAMS.iter().filter(|(f, _, _)| named(f)).map(|(f, th, what)| (f.to_string(), th.to_string(), what.to_string(), 0)).collect()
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

/// Whether Wine is on the machine under `root`, as phai-display looks (`shell::wine_here`): it is on neither
/// CD since 2026-12-14, and what needs it shows again where someone installed it.
pub fn wine_here(root: &Path) -> bool {
    ["usr/bin/wine", "usr/local/bin/wine"].iter().any(|p| root.join(p).is_file())
}

/// The Windows programs installed under `home`, by name, not sized yet (a box may hold thousands of files).
/// Without Wine, a box that no program names is listed too, by its own name: nothing can be installing into
/// it, and `phai-win remove` takes it by its folder's name.
fn windows_names(home: &Path, wine: bool) -> Vec<WinApp> {
    let mut v: Vec<WinApp> = std::fs::read_dir(home.join(WIN_APPS))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().strip_suffix(".app")?.to_string();
            let text = std::fs::read_to_string(e.path()).ok()?;
            let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).map(|v| v.trim().to_string());
            Some(WinApp { id, name: get("name")?, boxed: get("box")?, icon: get("icon").filter(|i| !i.is_empty()), size: 0 })
        })
        .collect();
    if !wine {
        let named: std::collections::HashSet<String> = v.iter().map(|a| a.boxed.clone()).collect();
        for e in std::fs::read_dir(home.join(WIN_BOXES)).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            let id = e.file_name().to_string_lossy().into_owned();
            // the names phai-win takes for a box
            if named.contains(&id) || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                continue;
            }
            let name = std::fs::read_to_string(e.path().join("name")).map(|n| n.trim().to_string()).ok().filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
            v.push(WinApp { name, boxed: id.clone(), id, icon: None, size: 0 });
        }
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// The same with each box's size.
pub fn windows_apps(home: &Path, wine: bool) -> Vec<WinApp> {
    let mut v = windows_names(home, wine);
    for a in &mut v {
        a.size = size_of(&home.join(WIN_BOXES).join(&a.boxed));
    }
    v
}

/// A size as a person reads it.
pub fn size_words(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if b > 0 && b < 1_048_576 {
        // a small program is never "0 MB"
        format!("{} KB", b.div_ceil(1024))
    } else {
        format!("{mb:.0} MB")
    }
}

pub struct Center {
    live: Live,
    pub page: usize,
    /// The release file's words: (pretty name, version, product).
    pub system: (String, String, String),
    /// The update offered, what is being done, the thread that does it, and the version just installed.
    pub offer: Option<Offer>,
    pub work: Work,
    /// Opening the update page looks at once (a machine's window; not a picture or a test).
    pub looks: bool,
    job: Option<Job>,
    pub installed: Option<String>,
    pub said: String,
    /// The Windows programs' page: the programs, and the one chosen in its list (Studio's list
    /// `winlist`: it draws the rows and takes clicks, ↑ ↓ Home End and the wheel itself).
    pub windows: Vec<WinApp>,
    pub chosen: Option<usize>,
    /// Wine is on this machine, and the person's home (where phai-win keeps its boxes).
    pub wine: bool,
    pub home: PathBuf,
    /// The page is in the side list: with Wine, or while an earlier Wine's boxes are left to remove.
    has_windows: bool,
    /// What โปรแกรมในเครื่อง lists (the programs, Alpine's packages, the machine's root), laid out again when a
    /// header is pressed, and the column it is sorted by (None: as Phai orders them).
    listed: (Vec<(String, String, String, u64)>, usize, PathBuf),
    sort: Option<(usize, bool)>,
    /// The opening asked of the desktop, its answer awaited, and the program's name.
    asked: Option<(phai_ui::drawn::OwnerAsked, String)>,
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

impl Center {
    pub fn new(release_text: &str) -> Center {
        let mut c = Center { live: Live { css: crate::center_ui::sheet(), ..Live::default() }, page: 0, system: release(release_text), offer: None, work: Work::Idle, looks: false, job: None, installed: None, said: String::new(), windows: Vec::new(), chosen: None, wine: wine_here(Path::new("/")), home: std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default(), has_windows: false, listed: Default::default(), sort: None, asked: None };
        c.state("กด หาอัปเดต เพื่อดูว่ามีรุ่นใหม่ไหม", &format!("ดูที่ {} และแฟลชไดรฟ์ที่เสียบอยู่", phai_update::web::Site::of_machine().map(|s| s.host).unwrap_or_default()));
        c.show(0);
        c
    }

    pub fn show(&mut self, page: usize) {
        // looked at again at each page, not while on it: after the last box is removed the page stays to say so
        self.has_windows = self.wine || !windows_names(&self.home, self.wine).is_empty();
        let page = if page == 2 && !self.has_windows { 0 } else { page };
        self.page = page;
        let id = ["installed", "updates", "windows"][page];
        if page == 2 {
            self.load_windows();
        }
        if page == 0 {
            let alpine = std::fs::read_to_string("/lib/apk/db/installed").map(|t| t.lines().filter(|l| l.starts_with("P:")).count()).unwrap_or(0);
            let mut here = ours(Path::new("/"));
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

    /// โปรแกรมในเครื่อง: the system, each of Phai's programs by its name and its file's, then how many
    /// of Alpine's packages are under them.
    pub fn set_ours(&mut self, here: Vec<(String, String, String, u64)>, alpine: usize) {
        self.set_ours_in(here, alpine, Path::new("/"));
    }

    /// The same, each program's own icon read from the machine under `root` (crate::icons).
    pub fn set_ours_in(&mut self, here: Vec<(String, String, String, u64)>, alpine: usize, root: &Path) {
        self.listed = (here, alpine, root.to_path_buf());
        self.lay_ours();
    }

    /// The page as a table: each program's icon and name, what it is for, its size at the right (the owner, 2027-01-01:
    /// "มันน่าจะมีรายละเอียดบอกว่า โปรแกรมนี้ทำอะไร เป็น column และ size อยู่ขวาสุด"), under [`GROUPS`]' headings; a
    /// header pressed sorts within each. The program chosen stays chosen.
    fn lay_ours(&mut self) {
        let (here, alpine, root) = &self.listed;
        let server = self.system.2 == "server";
        let pictured = |row: Row, name: &str| match crate::icons::family(name) {
            Some((w, h, rgba)) => row.picture(w, h, rgba),
            None => row.icon("window"),
        };
        let mut rows = vec![pictured(Row::new("system", self.system.0.as_str()).cells([format!("ระบบของเครื่องนี้ มีโปรแกรมของไผ่ {} ตัว", here.len()), String::new()]), if server { "server" } else { "window" })];
        let row_of = |(file, th, what, size): &(String, String, String, u64)| {
            // without Wine it installs nothing: it only says that such a file does not open
            let what = if file == "phai-win" && !self.wine { "บอกเมื่อไฟล์เป็นโปรแกรมของ Windows ที่ไผ่เปิดไม่ได้" } else { what };
            let row = Row::new(file.as_str(), th.as_str()).cells([what.to_string(), if *size == 0 { String::new() } else { size_words(*size) }]);
            match crate::icons::of(file, root) {
                Some((w, h, rgba)) => row.picture(w, h, rgba),
                None => row.icon("window"),
            }
        };
        for (g, name) in GROUPS.iter().enumerate() {
            let mut these: Vec<_> = here.iter().filter(|p| group(&p.0, server) == g).collect();
            if let Some((by, down)) = self.sort {
                match by {
                    0 => these.sort_by(|a, b| a.1.cmp(&b.1)),
                    1 => these.sort_by(|a, b| a.2.cmp(&b.2)),
                    _ => these.sort_by_key(|p| p.3),
                }
                if down {
                    these.reverse();
                }
            }
            if !these.is_empty() {
                rows.push(Row::heading(*name));
                rows.extend(these.into_iter().map(row_of));
            }
        }
        if *alpine > 0 {
            rows.push(Row::heading("ของคนอื่น"));
            rows.push(pictured(Row::new("alpine", "ซอฟต์แวร์ของ Alpine").cells([format!("ซอฟต์แวร์ฟรีที่อยู่ใต้โปรแกรมของไผ่ {alpine} แพ็กเกจ"), String::new()]), "install"));
        }
        let old = self.live.lists.remove("ours");
        let chosen = old.as_ref().and_then(|l| l.rows.get(l.chosen?)).map(|r| r.id.clone());
        let mut l = List::new(rows);
        l.view = View::Details;
        l.roomy = true;
        l.font = 13.5;
        // the widths a person dragged are kept
        l.columns = match old {
            Some(o) if !o.columns.is_empty() => o.columns,
            _ => vec![Column::new("โปรแกรม", 310), Column::new("ใช้ทำอะไร", 260).share(), Column::new("ขนาด", 92).right()],
        };
        l.sort = self.sort;
        l.chosen = chosen.and_then(|id| l.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("ours".into(), l);
        self.buttons();
    }

    /// The program chosen in โปรแกรมในเครื่อง: its row's name, and what opens it when it has a window.
    fn picked(&self) -> Option<(&Row, Option<&'static str>)> {
        let l = self.live.lists.get("ours")?;
        let row = l.rows.get(l.chosen?)?;
        Some((row, opens(&row.id, self.system.2 == "server")))
    }

    /// The program chosen is opened by the desktop (phai-display): the office's policy holds, and one
    /// that needs the machine's keeper asks the password there. Its answer comes in the tick.
    fn open_picked(&mut self) {
        let Some((name, Some(cmd))) = self.picked().map(|(r, c)| (r.words.clone(), c)) else { return };
        match phai_ui::drawn::ask_owner_answered(&["open", cmd]) {
            Ok(a) => {
                self.asked = Some((a, name.clone()));
                self.live.set_text("open_note", format!("กำลังเปิด {}", name.split(" · ").next().unwrap_or(&name)));
            }
            Err(_) => self.live.set_text("open_note", "เปิดไม่ได้ ลองเปิดจากเมนูไผ่"),
        }
    }

    /// The Windows programs read again (after one is removed, or when the page opens).
    pub fn load_windows(&mut self) {
        let apps = windows_apps(&self.home, self.wine);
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
        let working = self.work != Work::Idle;
        let on_windows = self.page == 2;
        for (id, show) in [("now", on_updates), ("state", on_updates), ("detail", on_updates), ("news", on_updates && self.offer.is_some()), ("doing", on_updates && working), ("bar", on_updates && working), ("stop", on_updates && matches!(self.work, Work::Fetching(..))), ("find", on_updates && !working), ("install", on_updates && !working && self.offer.is_some()), ("restart", on_updates && !working && self.offer.is_none() && self.installed.is_some()), ("remove", on_windows && self.chosen.is_some()), ("windows", self.has_windows), ("winlist", on_windows && !self.windows.is_empty()), ("ours", self.page == 0), ("open", self.page == 0 && self.picked().is_some_and(|p| p.1.is_some())), ("open_note", self.page == 0)] {
            if show {
                self.live.hidden.remove(id);
            } else {
                self.live.hidden.insert(id.to_string());
            }
        }
    }

    /// The update page's two lines.
    fn state(&mut self, state: &str, detail: &str) {
        let now = format!("รุ่นที่ใช้อยู่: {}", self.system.0);
        self.live.set_text("now", &now);
        self.live.set_text("state", state);
        self.live.set_text("detail", detail);
    }

    /// What the thread said.
    pub fn heard(&mut self, s: Said) {
        match s {
            Said::Now(w) => {
                let (words, part) = match &w {
                    Work::Fetching(a, b) => (format!("กำลังดาวน์โหลด {} จาก {}", size_words(*a), size_words(*b)), *a as f32 / (*b).max(1) as f32 * 0.7),
                    Work::Installing(Some(Doing::BackingUp)) => ("กำลังสำรองข้อมูลก่อนอัปเดต".into(), 0.8),
                    Work::Installing(Some(Doing::Applying)) => ("กำลังวางไฟล์รุ่นใหม่ อย่าปิดเครื่อง".into(), 0.95),
                    Work::Installing(_) => ("กำลังตรวจลายเซ็นและไฟล์ทุกไฟล์".into(), 0.72),
                    Work::Looking => ("กำลังดูแฟลชไดรฟ์และเว็บอัปเดต".into(), 0.3),
                    Work::Idle => (String::new(), 0.0),
                };
                self.live.set_text("doing", &words);
                self.live.value.insert("bar".into(), part);
                self.work = w;
            }
            Said::Looked(found, web) => {
                self.work = Work::Idle;
                self.offer = offer(&found, web.as_ref().ok(), &self.system.2, &self.system.1);
                self.show_offer(&found, web.as_ref().err());
            }
            Said::Ended(Ok(v)) => {
                self.work = Work::Idle;
                self.offer = None;
                self.state(&format!("ติดตั้งรุ่น {v} แล้ว"), "เริ่มเครื่องใหม่เพื่อใช้รุ่นใหม่ทั้งหมด");
                // looked for again before the restart: this one is not offered twice
                self.system.1 = v.clone();
                self.installed = Some(v);
            }
            Said::Ended(Err(why)) => {
                self.work = Work::Idle;
                let v = self.offer.as_ref().map(|o| o.version.clone()).unwrap_or_default();
                self.state(&format!("ยังไม่ได้ติดตั้งรุ่น {v}"), &why);
            }
        }
        self.buttons();
    }

    fn show_offer(&mut self, found: &[Found], web: Option<&Trouble>) {
        let Some(o) = self.offer.clone() else {
            // the website's trouble, or a file that cannot be used, said; else this is the newest
            let bad = found.iter().find_map(|f| f.read.as_ref().err().map(|_| f.file.file_name().unwrap_or_default().to_string_lossy().into_owned()));
            match (web, bad) {
                (_, Some(f)) => self.state("ยังไม่มีรุ่นใหม่ให้ติดตั้ง", &format!("ไฟล์ {f} ใช้ไม่ได้ ลายเซ็นไม่ใช่ของไผ่หรือไฟล์เสีย")),
                (Some(t), None) => self.state("ยังไม่มีรุ่นใหม่ให้ติดตั้ง", &trouble(t)),
                (None, None) => self.state("ใช้รุ่นใหม่ที่สุดอยู่แล้ว", "ไม่ต้องทำอะไร"),
            }
            return;
        };
        let place = match &o.at {
            At::File(_) => "ไฟล์ในเครื่องนี้หรือแฟลชไดรฟ์".to_string(),
            At::Web(s, _) => s.host.clone(),
        };
        let detail: Vec<String> = [day(&o.made), size_words(o.size), place].into_iter().filter(|w| !w.is_empty()).collect();
        self.state(&format!("มีรุ่นใหม่ {}", o.version), &detail.join(" · "));
        let lang = phai_surface::words::language();
        let mut rows = Vec::new();
        for (v, news) in &o.news {
            rows.push(Row { heading: true, ..Row::new(v.as_str(), format!("มีอะไรใหม่ในรุ่น {v}")) });
            let lines = news.of(if lang.is_empty() { "th" } else { &lang });
            if lines.is_empty() {
                rows.push(Row::new("none", "ไม่ได้บอกไว้"));
            }
            rows.extend(lines.into_iter().map(|(a, b)| Row::new(a, a).more(b).icon("ok")));
        }
        let mut list = List::new(rows);
        // every row is as tall as the lines asked for: two only when a detail needs them
        list.more_lines = if list.rows.iter().any(|r| r.more.chars().count() > 60) { 2 } else { 1 };
        self.live.lists.insert("news".into(), list);
    }

    /// An update offered by the website, for the picture.
    pub fn sample(&mut self) {
        let news = |v: &[&str]| phai_update::News(v.iter().map(|w| ("th".into(), w.to_string())).collect());
        let site = phai_update::web::Site::parse(phai_update::web::URL);
        let release = phai_update::releases::Release { product: self.system.2.clone(), version: "1.0.1".into(), from: None, made: "2026-12-19T09:00:00Z".into(), file: "x.phu".into(), size: 48 << 20, sha256: [0; 32], news: news(&["สตูดิโอไผ่มากับเครื่อง | ออกแบบและสร้างโปรแกรมได้เลย ไม่ต้องต่อเน็ต", "ธีมสว่างขึ้นทุกสี | พื้นขาวนุ่มตา มีป่าไผ่สีอ่อน", "Firefox อยู่ในกรอบหน้าต่างของไผ่", "อัปเดตผ่านเว็บได้แล้ว | บอกว่ามีอะไรใหม่ก่อนติดตั้งทุกครั้ง"]) };
        self.heard(Said::Looked(Vec::new(), site.map(|s| (s, phai_update::releases::Releases { made: String::new(), list: vec![release] })).ok_or(Trouble::Stopped)));
    }

    /// The update page opened by a person: it looks by itself, until something is found or installed.
    pub fn look_on_opening(&mut self) {
        if self.page == 1 && self.offer.is_none() && self.installed.is_none() {
            self.look();
        }
    }

    fn look(&mut self) {
        if self.work != Work::Idle {
            return;
        }
        self.offer = None;
        self.state("กำลังหาอัปเดต", "");
        self.begin(Work::Looking, updates::look_for(places(), phai_update::trusted_keys(Path::new(phai_update::KEYS_DIR))));
    }

    fn begin(&mut self, w: Work, j: Job) {
        self.installed = None;
        self.heard(Said::Now(w));
        self.job = Some(j);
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
        if self.looks {
            self.look_on_opening();
        }
    }

    fn open(&mut self, _sender: &Control) {
        self.open_picked();
    }

    /// ถอนออก: asks first (the whole box goes: the program, its settings, what it kept inside).
    fn remove(&mut self, _sender: &Control) {
        let Some(a) = self.chosen.and_then(|i| self.windows.get(i)) else { return };
        let msg = format!("{} และทุกอย่างในกล่องของมัน ({}) จะถูกลบทั้งหมด เอกสารที่เก็บไว้ในโฟลเดอร์ของคุณยังอยู่ครบ", a.name, size_words(a.size));
        self.live.dialog = Some(phai_surface::Dialog::confirm("ถอนโปรแกรมออก", &msg, "ยกเลิก", "ถอนออก"));
    }

    fn find(&mut self, _sender: &Control) {
        self.look();
    }

    fn install(&mut self, _sender: &Control) {
        let Some(o) = self.offer.clone().filter(|_| self.work == Work::Idle) else { return };
        let first = match &o.at {
            At::File(_) => Work::Installing(None),
            At::Web(..) => Work::Fetching(0, o.size),
        };
        self.begin(first, updates::install(o));
    }

    /// The desktop's own question comes up (ศูนย์โปรแกรม restarts nothing itself).
    fn restart(&mut self, _sender: &Control) {
        if phai_ui::drawn::ask_owner_answered(&["restart"]).is_err() {
            self.live.set_text("detail", "สั่งจากตรงนี้ไม่ได้ เลือกเริ่มเครื่องใหม่จากเมนูไผ่");
        }
    }

    fn stop(&mut self, _sender: &Control) {
        if let Some(j) = &self.job {
            updates::stop(j);
        }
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

    fn busy(&self) -> bool {
        self.work != Work::Idle
    }

    fn tick(&mut self) -> bool {
        use std::sync::mpsc::TryRecvError;
        let mut changed = false;
        if let Some((a, name)) = &mut self.asked {
            let said = a.answers();
            let words = match said.last() {
                Some(phai_ui::drawn::OwnerAnswer::No) => Some(format!("เปิด {} ไม่ได้", name.split(" · ").next().unwrap_or(name))),
                Some(_) => Some(String::new()),
                None if a.ended() => Some(String::new()),
                None => None,
            };
            if let Some(w) = words {
                self.asked = None;
                self.live.set_text("open_note", w);
                changed = true;
            }
        }
        while let Some(r) = self.job.as_ref().map(|j| j.said.try_recv()) {
            match r {
                Ok(s) => self.heard(s),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.job = None;
                    if self.work != Work::Idle {
                        // the thread fell: said, and the buttons come back
                        self.heard(Said::Ended(Err("งานหยุดกลางทาง กดใหม่อีกครั้ง".into())));
                    }
                }
            }
            changed = true;
        }
        changed
    }

    /// The window closes: a download stops (what came is kept); an install goes on without it.
    fn closing(&mut self) {
        if let Some(j) = &self.job {
            updates::stop(j);
        }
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
        if id == "ours" {
            // the file's own name too: what a technician looks for
            let note = match self.picked() {
                Some((r, Some(_))) => format!("ชื่อไฟล์ {}", r.id),
                Some((r, None)) if r.id == "phai-win" => "เปิดเองเมื่อดับเบิลคลิกไฟล์ .exe".into(),
                Some((r, None)) if r.id != "system" && r.id != "alpine" => format!("{} ทำงานอยู่ข้างหลัง ไม่มีหน้าต่างให้เปิด", r.id),
                _ => String::new(),
            };
            self.live.set_text("open_note", note);
            self.buttons();
        }
    }

    /// A header of the table pressed: sorted by it (sizes from the largest first), again the other way, a third
    /// time as Phai orders them.
    fn list_part(&mut self, id: &str, hit: ListHit) {
        let (ListHit::Head(k), "ours") = (hit, id) else { return };
        let first = k == 2;
        self.sort = match self.sort {
            Some((by, down)) if by == k && down == first => Some((k, !first)),
            Some((by, _)) if by == k => None,
            _ => Some((k, first)),
        };
        self.lay_ours();
    }

    /// A program double-clicked opens, as เปิด does.
    fn open_row(&mut self, id: &str, _index: usize) {
        if id == "ours" {
            self.open_picked();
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
        // the list `ours` and the update page's controls have the rest
        if self.page == 2 {
            self.paint_windows(p, r);
        }
    }
}

impl Center {
    /// The page around the list: what to do when there is nothing, and what was just done.
    fn paint_windows(&mut self, p: &mut dyn Painter, r: Rect) {
        let t = phai_surface::look::theme(self.live.theme);
        if self.windows.is_empty() {
            p.text("ยังไม่มีโปรแกรมของ Windows ในเครื่อง", 14.0, r.x, r.y + 18, t.text, false);
            if self.wine {
                p.text("ดับเบิลคลิกไฟล์ .exe หรือ .msi แล้วกด ติดตั้ง โปรแกรมจะมาอยู่ที่นี่", 13.0, r.x, r.y + 44, t.dim, false);
            }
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

    /// One program, one form for both editions: each edition's page lists what its CD installs, the
    /// family's programs on both, the roles' only on the Server, the Desktop's apps only on the Desktop.
    #[test]
    fn both_editions_one_page_their_own_programs() {
        let (server, desktop) = (edition_programs("server"), edition_programs("desktop"));
        let has = |v: &[(String, String, String, u64)], f: &str| v.iter().any(|p| p.0 == f);
        for both in ["phai-center", "phai-files", "phai-display"] {
            assert!(has(&server, both) && has(&desktop, both), "{both}");
        }
        for own in ["phai-studio", "phai-dbstudio", "phai-desk", "phai-sql-server", "phai-desk-relay", "phs", "phai-win", "cargo"] {
            assert!(!has(&server, own) && !has(&desktop, own), "{own}: people install it themselves (docs/decisions.md 2026-12-23)");
        }
        assert!(has(&server, "phai-roles") && has(&desktop, "phai-roles"));
        assert!(!has(&server, "phai-browser") && !has(&desktop, "phai-browser"), "on no CD yet");
        assert!(server.len() >= 10 && desktop.len() >= 10, "{} {}", server.len(), desktop.len());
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
        // every name Thai then English, every program an icon of its own in the family's set
        for (f, th, _) in PROGRAMS {
            assert!(th.contains(" · "), "{f}: {th} has no English name");
            assert!(crate::icons::OF.iter().any(|(p, _)| *p == f), "{f} has no icon");
        }
        for (f, name) in crate::icons::OF {
            assert!(crate::icons::family(name).is_some_and(|(w, h, px)| w * h * 4 == px.len() && px.chunks(4).any(|p| p[3] > 200)), "{f}: {name} not drawn");
        }
        let root = std::env::temp_dir().join(format!("phai-center-ours-{}", std::process::id()));
        let bin = root.join("usr/local/bin");
        std::fs::create_dir_all(bin.join("phai-folder")).unwrap();
        for f in ["phai-wifi", "phai-files", "phai-newer", "wine", "phai-studio"] {
            std::fs::write(bin.join(f), [0u8; 10]).unwrap();
        }
        // Phai Studio lives in /opt/phai-studio (its file in bin is a small starter): its size is all of it
        std::fs::create_dir_all(root.join("opt/phai-studio/lib")).unwrap();
        std::fs::write(root.join("opt/phai-studio/lib/studio"), vec![0u8; 3 * 1_048_576]).unwrap();
        std::fs::create_dir_all(root.join("usr/share/icons/hicolor/256x256/apps")).unwrap();
        let png = phai_image::png::encode(&phai_icon::draw::Image { width: 2, height: 2, rgba: vec![200; 16] });
        let png_len = png.len() as u64;
        std::fs::write(root.join("usr/share/icons/hicolor/256x256/apps/phai-studio.png"), png).unwrap();
        let v = ours(&root);
        assert_eq!(v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["phai-files", "phai-studio", "phai-wifi", "phai-newer"]);
        assert!(v.iter().all(|x| x.3 > 0), "no installed program is 0: {v:?}");
        assert_eq!(v[1].3, 3 * 1_048_576 + 10 + png_len, "the starter, /opt/phai-studio and its icon");
        assert!(files_of("phai-studio").contains(&"/opt/phai-studio".to_string()));
        assert!(files_of("phs").contains(&"/usr/local/share/phs".to_string()));
        assert_eq!(files_of("phai"), ["/usr/local/bin/phai"]);
        assert!(files_of("phai-sound").contains(&"/usr/share/sounds/phai".to_string()));
        let mut c = Center::new("PRETTY_NAME=\"Phai Server 1.0.0\"\n");
        c.set_ours_in(v, 420, &root);
        let _ = std::fs::remove_dir_all(&root);
        let rows = c.live().lists["ours"].rows.clone();
        // under two headings: what is opened, and what works behind
        assert_eq!(rows.iter().filter(|r| r.heading).map(|r| r.words.as_str()).collect::<Vec<_>>(), [GROUPS[0], GROUPS[2], "ของคนอื่น"]);
        assert_eq!(rows.len(), 9);
        assert!(rows[0].cells[0].contains("4 ตัว") && rows[2].id == "phai-files" && rows[8].cells[0].contains("420 "));
        assert_eq!((rows[3].cells[1].as_str(), rows[2].cells[1].as_str()), ("3 MB", "1 KB"));
        // the sizes' header pressed: the largest first within each heading, then the smallest, then as before
        c.live.lists.get_mut("ours").unwrap().chosen = Some(3);
        let order = |c: &Center| c.live().lists["ours"].rows.iter().filter(|r| !r.heading).map(|r| r.id.clone()).collect::<Vec<_>>();
        let plain = order(&c);
        Program::list_part(&mut c, "ours", ListHit::Head(2));
        assert_eq!(order(&c)[1..3], ["phai-studio", "phai-files"]);
        assert_eq!(c.picked().unwrap().0.id, "phai-studio", "the program chosen stays chosen");
        Program::list_part(&mut c, "ours", ListHit::Head(2));
        assert_eq!(order(&c)[1..3], ["phai-files", "phai-studio"]);
        Program::list_part(&mut c, "ours", ListHit::Head(2));
        assert_eq!(order(&c), plain);
        Program::list_part(&mut c, "winlist", ListHit::Head(0));
        assert_eq!(order(&c), plain, "another list's header is not this one's");
        assert!(!c.live().hidden.contains("ours"));
        c.show(1);
        assert!(c.live().hidden.contains("ours"));
    }

    /// A program with a window shows เปิด when it is chosen, one that runs behind says so; what it asks
    /// for is a program the desktop of that edition has.
    #[test]
    fn a_program_chosen_can_be_opened() {
        for (edition, server) in [("server", true), ("desktop", false)] {
            let mut c = Center::new(&format!("VARIANT_ID={edition}\n"));
            c.set_ours(edition_programs(edition), 3);
            assert!(c.live().hidden.contains("open"), "nothing chosen yet");
            let n = c.live().lists["ours"].rows.len();
            for i in 0..n {
                c.live.lists.get_mut("ours").unwrap().chosen = Some(i);
                Program::chose(&mut c, "ours", i);
                let file = c.live().lists["ours"].rows[i].id.clone();
                assert_eq!(!c.live().hidden.contains("open"), opens(&file, server).is_some(), "{file}");
            }
            assert!(opens("phai-files", server).is_some() && opens("phai-init", server).is_none() && opens("system", server).is_none());
            c.show(1);
            assert!(c.live().hidden.contains("open") && c.live().hidden.contains("open_note"));
        }
        assert_eq!((opens("phai-dns", true), opens("phai-dns", false)), (Some("phai-roles dns"), None));
        assert_eq!((opens("phai-keys", true), opens("phai-keys", false)), (Some("admin-keys"), Some("phai-keys")));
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
        let v = windows_apps(&home, true);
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
        let r = FORM.rect(Rect::new(0, 0, 980, 640), "winlist").unwrap();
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

    /// Without Wine there is no โปรแกรม Windows page: not in the side list, not by a click where it was, by Tab and
    /// Enter, or by its name; with Wine it is back; an earlier Wine's boxes keep it until they are removed.
    #[test]
    fn the_windows_page_only_where_it_can_do_something() {
        use phai_ui::drawn::{click, key, Key};
        let base = std::env::temp_dir().join(format!("phai-center-nowine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        std::fs::create_dir_all(home.join(WIN_APPS)).unwrap();
        std::fs::create_dir_all(home.join(WIN_BOXES)).unwrap();
        assert!(!wine_here(&base));
        std::fs::create_dir_all(base.join("usr/bin/wine")).unwrap();
        assert!(!wine_here(&base), "a folder of that name is not Wine");
        std::fs::create_dir_all(base.join("usr/local/bin")).unwrap();
        std::fs::write(base.join("usr/local/bin/wine"), "x").unwrap();
        assert!(wine_here(&base));

        let mut c = Center::new("VARIANT_ID=server\n");
        (c.wine, c.home) = (false, home.clone());
        c.set_ours(edition_programs("server"), 0);
        c.show(2);
        assert_eq!(c.page, 0, "asked for by name: the first page");
        assert!(c.live().hidden.contains("windows") && c.live().hidden.contains("winlist"));
        let nav = FORM.rect(Rect::new(0, 0, 980, 640), "windows").unwrap();
        click(&mut c, nav.x + 20, nav.y + 10);
        assert_eq!(c.page, 0);
        for _ in 0..12 {
            key(&mut c, Key::Tab, None);
            key(&mut c, Key::Enter, None);
            assert_ne!(c.page, 2, "Tab and Enter do not reach it");
        }
        // phai-win's row, on a machine that has it (no CD does since 2026-12-23), promises nothing, and no เปิด
        c.show(0);
        c.set_ours(PROGRAMS.iter().filter(|p| p.0 == "phai-files" || p.0 == "phai-win").map(|p| (p.0.into(), p.1.into(), p.2.into(), 0)).collect(), 0);
        let i = c.live().lists["ours"].rows.iter().position(|r| r.id == "phai-win").expect("listed where it is");
        assert!(!c.live().lists["ours"].rows[i].cells[0].contains("ติดตั้ง"));
        c.live.lists.get_mut("ours").unwrap().chosen = Some(i);
        Program::chose(&mut c, "ours", i);
        assert!(c.live().hidden.contains("open") && c.live().text["open_note"].contains(".exe"));

        // a box no program names, one phai-win would not take, a stray file: the first alone is listed
        std::fs::create_dir_all(home.join(WIN_BOXES).join("putty")).unwrap();
        std::fs::write(home.join(WIN_BOXES).join("putty/name"), "PuTTY\n").unwrap();
        std::fs::create_dir_all(home.join(WIN_BOXES).join("a b")).unwrap();
        std::fs::write(home.join(WIN_BOXES).join("note"), "x").unwrap();
        c.show(2);
        assert!(c.page == 2 && !c.live().hidden.contains("windows"), "an earlier Wine's box: kept");
        assert_eq!(c.windows.iter().map(|a| (a.id.as_str(), a.name.as_str())).collect::<Vec<_>>(), [("putty", "PuTTY")]);
        assert!(windows_apps(&home, true).is_empty(), "with Wine it may be one being installed");
        // removed: the page stays to say so, and is gone from the list when another is opened
        std::fs::remove_dir_all(home.join(WIN_BOXES).join("putty")).unwrap();
        c.load_windows();
        assert!(c.page == 2 && c.windows.is_empty() && !c.live().hidden.contains("windows"));
        c.show(1);
        assert!(c.live().hidden.contains("windows"));
        // Wine installed: back, with nothing in it yet
        c.wine = true;
        c.show(2);
        assert!(c.page == 2 && !c.live().hidden.contains("windows"));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Files on a flash drive and the website's list: the newest for this machine is offered, what is new in every
    /// version since its own said; a changed file and another product's are not.
    #[test]
    fn the_newest_update_is_offered_with_what_is_new() {
        use phai_update::{make_with, releases, releases::Release, web::Site, News};
        let dir = std::env::temp_dir().join(format!("phai-center-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let seed = [7u8; 32];
        let keys = [phai_crypto::ed25519::public_key(&seed)];
        let made = |product: &str, v: &str, news: &str| make_with(&seed, product, v, Some("0.1.0"), "2026-12-19T09:00:00Z", News(vec![("th".into(), news.into())]), &[("usr/local/bin/phai-calc".into(), 0o755, b"new".to_vec())]).unwrap();
        let good = made("desktop", "0.2.0", "ธีมสว่างขึ้น | ทุกสีมีพื้นขาว");
        std::fs::write(dir.join("a.phu"), &good).unwrap();
        std::fs::write(dir.join("b.phu"), made("server", "0.9.0", "x")).unwrap();
        let mut bad = made("desktop", "0.8.0", "x");
        let n = bad.len() / 2;
        bad[n] ^= 1;
        std::fs::write(dir.join("one-bit.phu"), &bad).unwrap();
        std::fs::write(dir.join("note.txt"), "not an update").unwrap();
        let found = updates::look(&[dir.clone()], &keys);
        assert_eq!((found.len(), found.iter().filter(|f| f.read.is_err()).count()), (3, 1), "only .phu files; the changed one refused");
        let site = Site::parse(phai_update::web::URL).unwrap();
        let list = |vs: &[&str]| releases::Releases { made: String::new(), list: vs.iter().map(|v| { let f = made("desktop", v, "จากเว็บ"); Release::of("x.phu", &f, &phai_update::read(&f, &keys).unwrap().manifest) }).collect() };

        let mut c = Center::new("VERSION_ID=0.1.0\nPRETTY_NAME=\"Phai Desktop 0.1.0\"\nVARIANT_ID=desktop\n");
        c.show(1);
        assert!(c.live().hidden.contains("install") && c.live().hidden.contains("bar") && !c.live().hidden.contains("find"));
        c.heard(Said::Now(Work::Looking));
        assert!(c.live().hidden.contains("find") && !c.live().hidden.contains("bar"), "it says what it is doing");
        // the same version in hand and on the website: the file at hand
        c.heard(Said::Looked(found.clone(), Ok((site.clone(), list(&["0.2.0"])))));
        assert!(matches!(&c.offer.as_ref().unwrap().at, At::File(f) if f.ends_with("a.phu")));
        assert!(c.live().text["state"].contains("0.2.0") && c.live().text["detail"].starts_with("19 ธ.ค. 2569"), "{:?}", c.live().text);
        let rows = &c.live().lists["news"].rows;
        assert!(rows.len() == 2 && rows[0].heading && rows[1].words == "ธีมสว่างขึ้น" && rows[1].more == "ทุกสีมีพื้นขาว");
        assert!(!c.live().hidden.contains("install"));
        // newer ones on the website: that one, and both versions' news
        c.heard(Said::Looked(found.clone(), Ok((site.clone(), list(&["0.3.0", "0.4.0"])))));
        assert!(matches!(&c.offer.as_ref().unwrap().at, At::Web(_, r) if r.version == "0.4.0"));
        assert_eq!(c.live().lists["news"].rows.iter().filter(|r| r.heading).count(), 2);
        // downloading: it may be stopped; installing: not
        c.heard(Said::Now(Work::Fetching(1 << 20, 4 << 20)));
        assert!(!c.live().hidden.contains("stop") && c.live().text["doing"].contains("1 MB จาก 4 MB"));
        c.heard(Said::Now(Work::Installing(Some(Doing::Applying))));
        assert!(c.live().hidden.contains("stop") && c.live().hidden.contains("install"));
        c.heard(Said::Ended(Err("x".into())));
        assert!(!c.live().hidden.contains("install"), "may be tried again");
        assert!(c.live().hidden.contains("restart"), "nothing was put in: nothing to restart for");
        c.heard(Said::Ended(Ok("0.4.0".into())));
        assert!(c.live().hidden.contains("install") && c.live().text["detail"].contains("เริ่มเครื่องใหม่"));
        assert!(!c.live().hidden.contains("restart"), "the button for what the words say");
        c.heard(Said::Looked(Vec::new(), Ok((site.clone(), list(&["0.4.0"])))));
        assert!(c.offer.is_none(), "not offered again before the restart");
        // no network and nothing in hand: said, nothing offered; a machine at the newest: said
        c.heard(Said::Looked(Vec::new(), Err(Trouble::Offline(String::new()))));
        assert!(c.offer.is_none() && c.live().text["detail"].contains("Wi-Fi"));
        c.heard(Said::Looked(Vec::new(), Ok((site, list(&["0.1.0"])))));
        assert!(c.offer.is_none() && c.live().text["state"].contains("ใหม่ที่สุด"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_day_in_thailand() {
        assert_eq!(day("2026-12-19T09:00:00Z"), "19 ธ.ค. 2569");
        assert_eq!(day("2026-12-31T17:00:00Z"), "1 ม.ค. 2570");
        assert_eq!((day("2028-02-28T20:00:00Z"), day("soon"), day("2026-13-01")), ("29 ก.พ. 2571".into(), String::new(), String::new()));
        assert!(updates::refusal("only the machine's administrators may").contains("เจ้าของเครื่อง"));
    }
}
