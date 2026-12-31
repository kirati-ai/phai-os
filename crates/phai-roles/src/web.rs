//! Web: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in web_ui.rs, which Phai Studio writes from web.phf.
//!
//! Phai Web, the management program of Phai Server's เว็บเซิร์ฟเวอร์ role (`phai-web serve`,
//! blueprint 7.1 decision 50; docs/web.md). It shows the office's sites, each with its address, its
//! folder and today's numbers, and writes only the role's settings, `/etc/phai/web.conf`, a site
//! at a time (phai_web::set_site, remove_site): the others and their comments as they were. A new
//! site's folder under /srv/web is made with a first page in it. SIGHUP tells the role to read the
//! settings again; turning it on and off is phaid's (`service-on name=web`), which also hands it
//! port 80 (the admin pages stay at /phai/ through it).
//!
//! What it bears:
//! - The role off or never on: sites can still be made ready; the window says they open when on.
//! - A settings file made by hand with a mistake: the window says which line, in Thai, and writes
//!   nothing the role's own parser would refuse (a name or path two sites want, a system folder).
//! - A name typed in Thai, in capitals, with a last dot, a path typed with or without `/`: refused
//!   or made right, with why in Thai.
//! - Busy sites: the numbers file changes every two seconds; the list is redrawn, the boxes being
//!   typed in are left alone.
//! - A removed site: only its settings go (asked twice); its folder and files stay.

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use crate::web_ui::{clicked, WebEvents, FORM};
use phai_ui::drawn::Program;
use phai_surface::{Control, Form, List, Live, Row};
use phai_web::{folder_ok, label_ok, name_ok, office_domain, pass_ok, remove_site, set_site, Day, Kind, Settings, Site, Stats, SETTINGS, SITES_HOME, STATS, STATUS};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};

/// The role is on: its runlevel link (the link itself; it points at /etc/init.d).
const ON: &str = "/etc/runlevels/default/phai-web";
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// The kinds, in the combo's order.
const KINDS: [&str; 3] = ["ชื่อของมันเอง", "ทางใต้ชื่อเครื่องนี้", "หน้าแรกของเครื่องนี้"];
/// What a site answers with, in the combo's order (ว2: passing requests on to a program).
const SERVES: [&str; 2] = ["ไฟล์ในโฟลเดอร์", "ส่งต่อให้โปรแกรม"];
/// How often the programs sites pass requests on to are knocked on (a connection opened and
/// closed: a program's log may show it, so not every two seconds).
const KNOCK_EVERY: Duration = Duration::from_secs(10);
const BROWSER: &str = "/usr/local/bin/phai-browser";

/// What the window knows of the machine, from its files (or given, in tests and pictures).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub settings: String,
    /// The status file's fields; None when the role is not running.
    pub status: Option<BTreeMap<String, String>>,
    pub stats: Stats,
    /// Each site's last log line (read for the one chosen on the machine; given in examples).
    pub last: BTreeMap<String, String>,
    pub on: bool,
    pub host: String,
    pub domain: String,
    /// Whether each site that passes requests on has its program answering (a connection taken).
    pub answers: BTreeMap<String, bool>,
}

/// Each site that passes requests on and is on: does its program take a connection (in a fifth
/// of a second, so the window never waits long).
#[cfg(unix)]
pub fn knock(s: &Settings) -> BTreeMap<String, bool> {
    s.sites
        .iter()
        .filter(|site| site.on)
        .filter_map(|site| {
            let a: std::net::SocketAddr = site.pass.as_ref()?.parse().ok()?;
            Some((site.id.clone(), std::net::TcpStream::connect_timeout(&a, Duration::from_millis(200)).is_ok()))
        })
        .collect()
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        Seen {
            settings: read(SETTINGS),
            status: std::fs::read_to_string(STATUS).ok().map(|t| phai_sys::parse_status(&t)),
            stats: Stats::from_json(&read(STATS)),
            last: BTreeMap::new(),
            on: std::fs::symlink_metadata(ON).is_ok(),
            host: read("/etc/hostname").trim().to_string(),
            domain: office_domain(&read("/etc/phai/dns.conf"), &read("/etc/phai/dhcp.conf")),
            answers: Settings::parse(&read(SETTINGS)).map(|s| knock(&s)).unwrap_or_default(),
        }
    }

    /// An office's Server as an example (a picture of the window on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example(day: i64) -> Seen {
        let mut stats = Stats::default();
        for (i, p) in ["/", "/", "/news/", "/", "/forms/leave.pdf", "/news/", "/"].iter().enumerate() {
            stats.record(day, "intranet", p, 200, 18_000 + i as u64 * 9_000, 4 + i as u64);
        }
        stats.record(day, "intranet", "/report/", 200, 220_000, 820);
        stats.record(day, "intranet", "/old.html", 404, 900, 1);
        stats.record(day, "wiki", "/", 200, 7_000, 3);
        Seen {
            settings: "# the office's sites\n[site intranet]\nname = intranet\nfolder = /srv/web/intranet\n\n[site wiki]\npath = /wiki\nfolder = /srv/web/wiki\n\n[site desk]\nname = desk\npass = 127.0.0.1:7070\n\n[site photos]\nname = photos\nfolder = /srv/web/photos\non = no\n".into(),
            status: Some(phai_sys::parse_status("state = serving\nsites = 4\non = 3\ndomain = home.arpa\n")),
            stats,
            last: [("intranet".to_string(), "2026-12-09 14:02:11 192.168.50.101 GET /news/ 200 27000 9ms".to_string())].into(),
            on: true,
            host: "office-srv".into(),
            domain: "home.arpa".into(),
            answers: [("desk".to_string(), true)].into(),
        }
    }
}

/// The settings as the role takes them, or what is wrong in Thai.
pub fn parsed(text: &str) -> Result<Settings, String> {
    Settings::parse(text).map_err(|p| format!("ไฟล์ตั้งค่า {SETTINGS} บรรทัด {} ไม่ถูก: {}", p[0].line, p[0].th))
}

/// Where a site is opened.
pub fn url(site: &Site, server: &str, domain: &str) -> String {
    let me = if server.is_empty() { "เครื่องนี้".to_string() } else { format!("{server}.{domain}") };
    // a site that is HTTPS only (ว4) is given by its HTTPS address
    let s = if site.https_only { "https" } else { "http" };
    match &site.kind {
        Kind::Names(n) if n[0].contains('.') => format!("{s}://{}/", n[0]),
        Kind::Names(n) => format!("{s}://{}.{domain}/", n[0]),
        Kind::Path(p) => format!("{s}://{me}{p}/"),
        Kind::Home => format!("{s}://{me}/"),
    }
}

/// Bytes as people read them.
pub fn size(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} B"),
    }
}

/// The sites as rows: by the order in the file, each with where it opens, its folder and today.
#[cfg(test)]
pub fn rows(s: &Settings, stats: &Stats, server: &str, domain: &str) -> Vec<Row> {
    rows_with(s, stats, server, domain, &BTreeMap::new())
}

/// [`rows`] with whether each passing site's program answers (`answers`; a site not in it: not
/// known yet, nothing said).
pub fn rows_with(s: &Settings, stats: &Stats, server: &str, domain: &str, answers: &BTreeMap<String, bool>) -> Vec<Row> {
    s.sites
        .iter()
        .map(|site| {
            let words = match &site.kind {
                Kind::Names(n) => n.join(" "),
                Kind::Path(p) => p.clone(),
                Kind::Home => "หน้าแรกของเครื่องนี้".into(),
            };
            let today = match stats.sites.get(&site.id) {
                _ if !site.on => "หยุดอยู่".to_string(),
                Some(d) => format!("วันนี้ {} ครั้ง", d.requests),
                None => "วันนี้ยังไม่มีใครเปิด".to_string(),
            };
            let icon = match site.kind {
                Kind::Names(_) => "web",
                Kind::Path(_) => "folder",
                Kind::Home => "home",
            };
            let what = match &site.pass {
                Some(p) if answers.get(&site.id) == Some(&false) => format!("ส่งต่อให้ {p} (โปรแกรมไม่ตอบ)"),
                Some(p) => format!("ส่งต่อให้ {p}"),
                None if site.php => format!("{} · PHP", site.folder),
                None => site.folder.clone(),
            };
            let icon = if site.pass.is_some() && site.on { "share" } else { icon };
            Row::new(site.id.as_str(), words).more(format!("{} · {what} · {today}", url(site, server, domain))).icon(if site.on { icon } else { "cancel" })
        })
        .collect()
}

/// Today's numbers of one site, in Thai.
pub fn today_words(d: Option<&Day>) -> (String, String) {
    let Some(d) = d.filter(|d| d.requests > 0) else { return ("วันนี้ยังไม่มีใครเปิดเว็บนี้".into(), String::new()) };
    let mut t = format!("วันนี้ {} ครั้ง · {}", d.requests, size(d.bytes));
    if d.missing > 0 {
        t += &format!(" · ไม่พบหน้า {}", d.missing);
    }
    if d.errors > 0 {
        t += &format!(" · ผิดพลาด {}", d.errors);
    }
    if !d.slow_path.is_empty() {
        t += &format!(" · ช้าสุด {} {} ms", d.slow_path, d.slow_ms);
    }
    let top = Stats::top(d, 5).into_iter().map(|(p, n)| format!("{p} ({n})")).collect::<Vec<_>>().join(" · ");
    (t, if top.is_empty() { top } else { format!("เปิดบ่อย: {top}") })
}

/// How the role is, in Thai.
pub fn state_words(on: bool, status: Option<&BTreeMap<String, String>>) -> String {
    let get = |k: &str| status.and_then(|s| s.get(k)).map(String::as_str).unwrap_or("");
    if !on {
        return "ปิดอยู่ กด เปิดใช้ แล้วเครื่องในออฟฟิศจะเปิดเว็บเหล่านี้ได้".into();
    }
    if status.is_none() {
        return "เปิดแล้ว กำลังเริ่มทำงาน…".into();
    }
    match get("state") {
        "serving" => format!("เปิดให้ดู {} จาก {} เว็บ · ชื่อลงท้าย .{} · หน้าจัดการเครื่องยังอยู่ที่ /phai/", get("on"), get("sites"), get("domain")),
        "waiting" => format!("รอพอร์ต 80 ว่าง ({})", get("reason")),
        "settings" => format!("ตั้งค่าไม่ถูก ใช้ค่าเดิมอยู่: {}", get("reason")),
        s => format!("{s}: {}", get("reason")),
    }
}

/// The site typed in the boxes: `kind` (KINDS' index), the name or path, the folder (empty:
/// /srv/web/ID). `editing`: the site being changed (its id and on stay), else a new one with an
/// id of its own. Err: why not, in Thai.
#[cfg(test)]
pub fn typed(s: &Settings, kind: usize, name: &str, folder: &str, editing: Option<&str>) -> Result<Site, String> {
    typed_with(s, kind, 0, name, folder, editing)
}

/// [`typed`] with what the site answers with: `serve` 0 its folder's files, 1 a program it
/// passes requests on to (ว2), whose address and port are in the folder box then.
pub fn typed_with(s: &Settings, kind: usize, serve: usize, name: &str, folder: &str, editing: Option<&str>) -> Result<Site, String> {
    if serve == 1 {
        let to = folder.trim();
        if to.is_empty() {
            return Err("ใส่ที่อยู่และพอร์ตของโปรแกรม เช่น 127.0.0.1:3000".into());
        }
        let Some(pass) = pass_ok(to) else {
            return Err(format!("ส่งต่อให้ {to} ไม่ได้: เขียนเป็นที่อยู่กับพอร์ต เช่น 127.0.0.1:3000 (ไม่ใช่ชื่อ และไม่ใช่พอร์ต 80 ของเครื่องนี้)"));
        };
        let mut site = typed_with(s, kind, 0, name, "", editing)?;
        site.folder = String::new();
        site.pass = Some(pass);
        return Ok(site);
    }
    let name = name.trim().to_ascii_lowercase();
    let (kind, want) = match kind {
        0 => {
            let names: Vec<String> = name.split([' ', ',']).filter(|w| !w.is_empty()).map(|w| w.trim_end_matches('.').to_string()).collect();
            if names.is_empty() {
                return Err("ใส่ชื่อของเว็บ เช่น intranet".into());
            }
            if let Some(bad) = names.iter().find(|n| !name_ok(n)) {
                return Err(format!("ชื่อ {bad} ใช้ไม่ได้: อังกฤษตัวเล็ก ตัวเลข - และจุด เช่น intranet"));
            }
            let first = names[0].split('.').next().unwrap_or("").to_string();
            (Kind::Names(names), first)
        }
        1 => {
            let p = name.trim_matches('/').to_string();
            if p.is_empty() {
                return Err("ใส่ทางของเว็บ เช่น wiki (เปิดเป็น ชื่อเครื่อง/wiki)".into());
            }
            if p == "phai" {
                return Err("/phai เป็นของหน้าจัดการเครื่อง ใช้ทางอื่น".into());
            }
            if !label_ok(&p) {
                return Err(format!("ทาง {p} ใช้ไม่ได้: อังกฤษตัวเล็ก ตัวเลข และ - คำเดียว เช่น wiki"));
            }
            (Kind::Path(format!("/{p}")), p)
        }
        _ => (Kind::Home, "home".into()),
    };
    let (id, on) = match editing.and_then(|id| s.site(id)) {
        Some(old) => (old.id.clone(), old.on),
        None => {
            // a new site's id: its name, then name-2, name-3... when taken
            let base = if label_ok(&want) { want } else { "site".into() };
            let mut id = base.clone();
            let mut n = 2;
            while s.site(&id).is_some() {
                id = format!("{base}-{n}");
                n += 1;
            }
            (id, true)
        }
    };
    let folder = folder.trim().trim_end_matches('/');
    let folder = if folder.is_empty() { format!("{SITES_HOME}/{id}") } else { folder.to_string() };
    if !folder_ok(&folder) {
        return Err(format!("โฟลเดอร์ {folder} เป็นเว็บไม่ได้: ต้องขึ้นต้นด้วย / และไม่ใช่โฟลเดอร์ของระบบ เช่น /srv/web/{id}"));
    }
    Ok(Site { id, kind, folder, pass: None, on, https_only: false, php: false })
}

/// The settings with `site` in them, checked by the role's own parser (a name or path another
/// site has is refused there). Err: in Thai.
pub fn with_site(text: &str, site: &Site) -> Result<String, String> {
    let t = set_site(text, site);
    match Settings::parse(&t) {
        Ok(_) => Ok(t),
        Err(p) => Err(p[0].th.clone()),
    }
}

/// A new site's folder, with a first page, when it is under /srv/web and not there yet; a folder
/// elsewhere must be there already.
#[cfg(unix)]
fn make_folder(site: &Site) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let p = std::path::Path::new(&site.folder);
    if p.is_dir() {
        return Ok(());
    }
    if p.exists() {
        return Err(format!("{} เป็นไฟล์ ไม่ใช่โฟลเดอร์", site.folder));
    }
    if !site.folder.starts_with(&format!("{SITES_HOME}/")) {
        return Err(format!("ไม่มีโฟลเดอร์ {}", site.folder));
    }
    std::fs::create_dir_all(p).map_err(|e| format!("สร้าง {} ไม่ได้: {e}", site.folder))?;
    let index = p.join("index.html");
    std::fs::write(&index, phai_web::starter_page(&site.id)).map_err(|e| format!("{}: {e}", index.display()))?;
    // read by phai-web, which runs as nobody
    for (f, mode) in [(std::path::Path::new(SITES_HOME), 0o755), (p, 0o755), (index.as_path(), 0o644)] {
        let _ = std::fs::set_permissions(f, std::fs::Permissions::from_mode(mode));
    }
    Ok(())
}

#[cfg(not(unix))]
fn make_folder(_: &Site) -> Result<(), String> {
    Ok(())
}

/// The last line of a site's log, read from its end.
#[cfg(unix)]
fn last_line(id: &str) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(format!("{}/{id}.log", phai_web::LOGS)).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(4096))).ok()?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).ok()?;
    String::from_utf8_lossy(&b).lines().rev().find(|l| !l.trim().is_empty()).map(str::to_string)
}

#[cfg(unix)]
fn stamps() -> [Option<SystemTime>; 4] {
    let m = |p: &str| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    [m(SETTINGS), m(STATUS), m(STATS), m(ON)]
}

#[cfg(not(unix))]
fn stamps() -> [Option<SystemTime>; 4] {
    [None; 4]
}

pub struct Web {
    live: Live,
    pub seen: Seen,
    pub settings: Result<Settings, String>,
    real: bool,
    looked: Instant,
    stamps: [Option<SystemTime>; 4],
    on_link: bool,
    job: Option<std::sync::mpsc::Receiver<String>>,
    /// Turning the role off was pressed once.
    confirm: bool,
    /// ลบเว็บนี้ was pressed once for this site.
    confirm_remove: Option<String>,
    /// The site the boxes show (None: a new one).
    editing: Option<String>,
    shown_kind: Option<usize>,
    shown_serve: Option<usize>,
    /// When the programs of passing sites were last knocked on.
    knocked: Instant,
}

impl Web {
    pub fn new(seen: Seen, real: bool) -> Web {
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::web_ui::sheet();
        live.set_items("kind", KINDS.iter().map(|k| k.to_string()).collect());
        live.set_items("serve", SERVES.iter().map(|k| k.to_string()).collect());
        let settings = parsed(&seen.settings);
        let on_link = seen.on;
        let mut w = Web { live, seen, settings, real, looked: Instant::now(), stamps: stamps(), on_link, job: None, confirm: false, confirm_remove: None, editing: None, shown_kind: None, shown_serve: None, knocked: Instant::now() };
        // the first site chosen, so its numbers show at once
        if w.settings.as_ref().is_ok_and(|s| !s.sites.is_empty()) {
            w.editing = w.settings.as_ref().ok().map(|s| s.sites[0].id.clone());
        }
        w.show(true);
        w
    }

    fn chosen_site(&self) -> Option<Site> {
        let id = self.live.chosen("sites")?.id.clone();
        self.settings.as_ref().ok()?.site(&id).cloned()
    }

    fn show(&mut self, boxes: bool) {
        let state = match &self.settings {
            Err(why) => why.clone(),
            Ok(_) => state_words(self.seen.on, self.seen.status.as_ref()),
        };
        self.live.set_text("state", state);
        self.live.set_text("toggle", if self.confirm { "ยืนยันปิด" } else if self.seen.on { "ปิดใช้" } else { "เปิดใช้" });
        let empty = Settings::default();
        let s = self.settings.as_ref().unwrap_or(&empty);
        let mut list = List::new(rows_with(s, &self.seen.stats, &self.seen.host, &self.seen.domain, &self.seen.answers));
        list.chosen = self.editing.as_ref().and_then(|id| list.rows.iter().position(|r| &r.id == id));
        self.live.lists.insert("sites".into(), list);
        let site = self.chosen_site();
        let (today, top) = match &site {
            Some(site) => today_words(self.seen.stats.sites.get(&site.id)),
            None => (String::new(), String::new()),
        };
        self.live.set_text("today", today);
        self.live.set_text("top", top);
        let last = site.as_ref().and_then(|site| self.last(&site.id)).map(|l| format!("ล่าสุด: {l}")).unwrap_or_default();
        self.live.set_text("last", last);
        if boxes {
            let (k, name) = match &site {
                Some(site) => match &site.kind {
                    Kind::Names(n) => (0, n.join(" ")),
                    Kind::Path(p) => (1, p.trim_start_matches('/').to_string()),
                    Kind::Home => (2, String::new()),
                },
                None => (0, String::new()),
            };
            // the folder box holds the program's address for a site that passes requests on
            let (serve, folder) = match &site {
                Some(Site { pass: Some(p), .. }) => (1, p.clone()),
                Some(site) => (0, site.folder.clone()),
                None => (0, String::new()),
            };
            self.live.choose("kind", Some(k));
            self.live.choose("serve", Some(serve));
            self.live.edits.insert("name".into(), phai_surface::edit::Edit::new(name));
            self.live.edits.insert("folder".into(), phai_surface::edit::Edit::new(folder));
            for (id, on) in [("https_only", site.as_ref().is_some_and(|s| s.https_only)), ("php", site.as_ref().is_some_and(|s| s.php))] {
                if on {
                    self.live.checked.insert(id.into());
                } else {
                    self.live.checked.remove(id);
                }
            }
        }
        self.kind_shown();
        self.buttons();
    }

    fn last(&self, id: &str) -> Option<String> {
        #[cfg(unix)]
        if self.real {
            return last_line(id);
        }
        self.seen.last.get(id).cloned()
    }

    /// The name box's label by the kind chosen; none for this server's first page.
    fn kind_shown(&mut self) {
        let k = self.live.chosen_index("kind").unwrap_or(0);
        self.shown_kind = Some(k);
        self.live.set_text("l_name", if k == 1 { "ทาง" } else { "ชื่อ" });
        let serve = self.live.chosen_index("serve").unwrap_or(0);
        self.shown_serve = Some(serve);
        self.live.set_text("l_folder", if serve == 1 { "ส่งต่อให้" } else { "โฟลเดอร์" });
    }

    /// The buttons that mean something for the site chosen (or none).
    fn buttons(&mut self) {
        self.live.off.clear();
        let site = self.chosen_site();
        if site.is_none() {
            for id in ["open", "pause", "remove"] {
                self.live.off.insert(id.into());
            }
        }
        if site.as_ref().is_some_and(|s| !s.on) {
            self.live.off.insert("open".into());
        }
        self.live.set_text("pause", if site.as_ref().is_some_and(|s| !s.on) { "เริ่ม" } else { "หยุด" });
        let asked = site.as_ref().is_some_and(|s| self.confirm_remove.as_deref() == Some(s.id.as_str()));
        self.live.set_text("remove", if asked { "ยืนยันลบ" } else { "ลบเว็บนี้" });
        if self.live.chosen_index("kind") == Some(2) {
            self.live.off.insert("name".into());
        }
        // PHP is for a site of files (ว3), not one that passes requests on
        if self.live.chosen_index("serve") == Some(1) {
            self.live.off.insert("php".into());
        }
    }

    fn text(&self, id: &str) -> String {
        self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default()
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    fn read_again(&mut self, boxes: bool) {
        #[cfg(unix)]
        if self.real {
            self.seen = Seen::read();
        }
        self.settings = parsed(&self.seen.settings);
        if self.editing.as_ref().is_some_and(|id| self.settings.as_ref().map(|s| s.site(id).is_none()).unwrap_or(true)) {
            self.editing = None;
        }
        self.show(boxes);
    }

    /// The settings written (whole, then renamed into place) and the role told to read them.
    fn write(&mut self, text: &str, done: &str) {
        if let Err(why) = parsed(text) {
            self.say(why);
            return;
        }
        if !self.real {
            self.seen.settings = text.to_string();
            self.read_again(true);
            self.say(done);
            return;
        }
        let r = std::fs::create_dir_all("/etc/phai").and_then(|_| std::fs::write(format!("{SETTINGS}.new"), text)).and_then(|_| std::fs::rename(format!("{SETTINGS}.new"), SETTINGS));
        match r {
            Ok(()) => {
                phai_sys::hup("phai-web serve");
                self.read_again(true);
                self.say(if self.seen.on { done.to_string() } else { format!("{done} จะเปิดได้เมื่อเปิดใช้") });
            }
            Err(e) => self.say(format!("บันทึกไม่ได้: {e}")),
        }
    }
}

impl WebEvents for Web {
    fn toggle(&mut self, _sender: &Control) {
        if self.job.is_some() {
            self.say("กำลังทำอยู่ รอสักครู่");
            return;
        }
        let on = !self.seen.on;
        if !on && !self.confirm {
            self.confirm = true;
            self.say("กด ยืนยันปิด เพื่อปิดทุกเว็บ หน้าจัดการเครื่องยังเปิดได้");
            self.show(false);
            return;
        }
        self.confirm = false;
        self.say(if on { "กำลังเปิดใช้…" } else { "กำลังปิดใช้…" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let _ = tx.send(if real { turn(on) } else { String::new() });
        });
        self.show(false);
    }

    fn open(&mut self, _sender: &Control) {
        let Some(site) = self.chosen_site() else { return };
        let u = url(&site, &self.seen.host, &self.seen.domain);
        if self.real && std::path::Path::new(BROWSER).exists() {
            match std::process::Command::new(BROWSER).arg(&u).spawn() {
                Ok(_) => self.say(format!("เปิด {u} แล้ว")),
                Err(e) => self.say(format!("เปิดเบราว์เซอร์ไผ่ไม่ได้: {e}")),
            }
        } else {
            self.say(format!("ที่อยู่: {u}"));
        }
    }

    fn pause(&mut self, _sender: &Control) {
        let Some(mut site) = self.chosen_site() else { return };
        site.on = !site.on;
        let done = if site.on { format!("เริ่ม {} แล้ว", site.id) } else { format!("หยุด {} แล้ว", site.id) };
        let text = set_site(&self.seen.settings, &site);
        self.write(&text, &done);
    }

    fn remove(&mut self, _sender: &Control) {
        let Some(site) = self.chosen_site() else { return };
        if self.confirm_remove.as_deref() != Some(site.id.as_str()) {
            self.confirm_remove = Some(site.id.clone());
            let kept = if site.pass.is_some() { "โปรแกรมของมันไม่ถูกแตะ".to_string() } else { format!("โฟลเดอร์ {} ยังอยู่", site.folder) };
            self.say(format!("กด ยืนยันลบ เพื่อลบเว็บ {} ({kept})", site.id));
            self.buttons();
            return;
        }
        self.confirm_remove = None;
        self.editing = None;
        let text = remove_site(&self.seen.settings, &site.id);
        let done = if site.pass.is_some() { format!("ลบเว็บ {} แล้ว", site.id) } else { format!("ลบเว็บ {} แล้ว ไฟล์ใน {} ยังอยู่", site.id, site.folder) };
        self.write(&text, &done);
    }

    fn new_site(&mut self, _sender: &Control) {
        self.editing = None;
        self.confirm_remove = None;
        if let Some(l) = self.live.lists.get_mut("sites") {
            l.chosen = None;
        }
        self.show(true);
        self.live.focus = Some("name".into());
        self.say("ใส่ชื่อของเว็บใหม่ แล้วกด บันทึก");
    }

    fn save(&mut self, _sender: &Control) {
        let Ok(s) = self.settings.clone() else {
            self.say("แก้ไฟล์ตั้งค่าที่ผิดก่อน แล้วค่อยบันทึก");
            return;
        };
        let editing = self.live.chosen("sites").map(|r| r.id.clone());
        let kind = self.live.chosen_index("kind").unwrap_or(0);
        let serve = self.live.chosen_index("serve").unwrap_or(0);
        let mut site = match typed_with(&s, kind, serve, &self.text("name"), &self.text("folder"), editing.as_deref()) {
            Ok(site) => site,
            Err(why) => return self.say(why),
        };
        site.https_only = self.live.checked.contains("https_only");
        site.php = serve == 0 && self.live.checked.contains("php");
        let text = match with_site(&self.seen.settings, &site) {
            Ok(t) => t,
            Err(why) => return self.say(why),
        };
        if self.real && site.pass.is_none() {
            if let Err(why) = make_folder(&site) {
                return self.say(why);
            }
        }
        let u = url(&site, &self.seen.host, &self.seen.domain);
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut done = if editing.is_some() { format!("บันทึก {} แล้ว", site.id) } else { format!("เพิ่ม {} แล้ว เปิดที่ {u}", site.id) };
        // a program not answering yet is said now, not found later by the office
        #[cfg(unix)]
        if self.real {
            if let Some(p) = &site.pass {
                let one = Settings { sites: vec![site.clone()] };
                if knock(&one).get(&site.id) == Some(&false) {
                    done += &format!(" (ยังไม่มีโปรแกรมตอบที่ {p})");
                }
            }
        }
        self.editing = Some(site.id.clone());
        self.write(&text, &done);
    }
}

/// phaid turns the role on or off (as จัดการเซิร์ฟเวอร์ does): its answer in Thai.
#[cfg(unix)]
fn turn(on: bool) -> String {
    let cmd = if on { "service-on" } else { "service-off" };
    match phai_ipc::call_with(cmd, vec![("name".into(), phai_json::Value::from("web"))], Some(Duration::from_secs(30))) {
        Ok(_) if on => "เปิดใช้แล้ว เว็บที่เปิดอยู่เปิดได้จากทุกเครื่องในออฟฟิศ".into(),
        Ok(_) => "ปิดใช้แล้ว หน้าจัดการเครื่องยังอยู่ที่ /phai/".into(),
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn(_: bool) -> String {
    String::new()
}

impl Program for Web {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::web_ui::OWN_SIZE
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        if c.id != "remove" {
            self.confirm_remove = None;
        }
        clicked(self, c);
    }

    /// Another site chosen: its numbers, and the boxes show it.
    fn chose(&mut self, id: &str, _index: usize) {
        if id == "sites" {
            self.editing = self.live.chosen("sites").map(|r| r.id.clone());
            self.confirm_remove = None;
            self.show(true);
        } else {
            self.buttons();
        }
    }

    /// Enter in the name or folder box saves.
    fn key(&mut self, k: phai_ui::drawn::Key) {
        if k == phai_ui::drawn::Key::Enter && matches!(self.live.focus.as_deref(), Some("name") | Some("folder")) {
            if let Some(c) = FORM.get("save") {
                WebEvents::save(self, c);
            }
        }
    }

    fn tick(&mut self) -> bool {
        let mut again = false;
        if self.live.chosen_index("kind") != self.shown_kind || self.live.chosen_index("serve") != self.shown_serve {
            let to_pass = self.live.chosen_index("serve") == Some(1) && self.shown_serve == Some(0);
            self.kind_shown();
            self.buttons();
            if to_pass {
                self.say("ใส่ที่อยู่และพอร์ต เช่น 127.0.0.1:3000");
            }
            again = true;
        }
        #[cfg(unix)]
        if self.real && self.knocked.elapsed() >= KNOCK_EVERY {
            self.knocked = Instant::now();
            if let Ok(s) = &self.settings {
                let a = knock(s);
                if a != self.seen.answers {
                    self.seen.answers = a;
                    self.show(false);
                    again = true;
                }
            }
        }
        if let Some(rx) = &self.job {
            if let Ok(words) = rx.try_recv() {
                self.job = None;
                self.read_again(false);
                if !words.is_empty() {
                    self.say(words);
                }
                again = true;
            }
        }
        if self.real && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            let s = stamps();
            #[cfg(unix)]
            let on = std::fs::symlink_metadata(ON).is_ok();
            #[cfg(not(unix))]
            let on = self.on_link;
            if s != self.stamps || on != self.on_link {
                self.stamps = s;
                self.on_link = on;
                self.read_again(false);
                again = true;
            }
        }
        again
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Web {
        Web::new(Seen::example(20_000), false)
    }

    #[test]
    fn the_sites_and_the_numbers_of_the_one_chosen() {
        let w = example();
        let rows = &w.live.lists["sites"].rows;
        assert_eq!(rows.iter().map(|r| r.words.as_str()).collect::<Vec<_>>(), ["intranet", "/wiki", "desk", "photos"]);
        assert_eq!(rows[0].more, "http://intranet.home.arpa/ · /srv/web/intranet · วันนี้ 9 ครั้ง");
        assert_eq!(rows[1].more, "http://office-srv.home.arpa/wiki/ · /srv/web/wiki · วันนี้ 1 ครั้ง");
        assert_eq!(rows[2].more, "http://desk.home.arpa/ · ส่งต่อให้ 127.0.0.1:7070 · วันนี้ยังไม่มีใครเปิด");
        assert!(rows[3].more.ends_with("หยุดอยู่"));
        // the first is chosen, its numbers shown
        assert_eq!(w.live.lists["sites"].chosen, Some(0));
        assert!(w.live.text["today"].starts_with("วันนี้ 9 ครั้ง · ") && w.live.text["today"].contains("ไม่พบหน้า 1") && w.live.text["today"].contains("ช้าสุด /report/ 820 ms"), "{}", w.live.text["today"]);
        assert!(w.live.text["top"].starts_with("เปิดบ่อย: / (4) · /news/ (2)"), "{}", w.live.text["top"]);
        assert!(w.live.text["last"].contains("GET /news/ 200"));
        assert_eq!(w.text("name"), "intranet");
        assert_eq!(w.live.text["state"], "เปิดให้ดู 3 จาก 4 เว็บ · ชื่อลงท้าย .home.arpa · หน้าจัดการเครื่องยังอยู่ที่ /phai/");
    }

    /// ว2: a site that passes requests on, from the boxes: its program's address checked, kept in
    /// the folder box when chosen again; its program not answering said on its row.
    #[test]
    fn a_site_that_passes_requests_on() {
        let mut w = example();
        WebEvents::new_site(&mut w, FORM.get("new").unwrap());
        w.live.edits.insert("name".into(), phai_surface::edit::Edit::new("api"));
        w.live.choose("kind", Some(1));
        w.live.choose("serve", Some(1));
        w.tick();
        assert_eq!(w.live.text["l_folder"], "ส่งต่อให้");
        assert!(w.live.text["said"].contains("127.0.0.1:3000"));
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.live.text["said"].contains("ใส่ที่อยู่และพอร์ต"), "nothing typed: {}", w.live.text["said"]);
        for bad in ["127.0.0.1:80", "erp.example.com:8080", "127.0.0.1"] {
            w.live.edits.insert("folder".into(), phai_surface::edit::Edit::new(bad));
            WebEvents::save(&mut w, FORM.get("save").unwrap());
            assert!(w.live.text["said"].starts_with(&format!("ส่งต่อให้ {bad} ไม่ได้")), "{bad}: {}", w.live.text["said"]);
        }
        w.live.edits.insert("folder".into(), phai_surface::edit::Edit::new("localhost:9000"));
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.seen.settings.ends_with("[site api]
path = /api
pass = 127.0.0.1:9000
"), "{}", w.seen.settings);
        // chosen again: the boxes as it was saved
        let i = w.live.lists["sites"].rows.iter().position(|r| r.id == "api").unwrap();
        w.live.lists.get_mut("sites").unwrap().chosen = Some(i);
        w.chose("sites", i);
        assert_eq!(w.live.chosen_index("serve"), Some(1));
        assert_eq!(w.text("folder"), "127.0.0.1:9000");
        // its program not answering, on its row
        w.seen.answers.insert("api".into(), false);
        w.show(false);
        assert!(w.live.lists["sites"].rows[i].more.contains("ส่งต่อให้ 127.0.0.1:9000 (โปรแกรมไม่ตอบ)"));
        // removed: nothing said of a folder
        WebEvents::remove(&mut w, FORM.get("remove").unwrap());
        assert!(w.live.text["said"].contains("โปรแกรมของมันไม่ถูกแตะ"));
    }

    #[test]
    fn a_new_site_from_the_boxes() {
        let mut w = example();
        WebEvents::new_site(&mut w, FORM.get("new").unwrap());
        assert_eq!(w.live.lists["sites"].chosen, None);
        assert!(w.live.off.contains("remove") && w.live.off.contains("pause"));
        w.live.edits.insert("name".into(), phai_surface::edit::Edit::new("ERP Erp.Example.com."));
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.seen.settings.ends_with("[site erp]\nname = erp erp.example.com\nfolder = /srv/web/erp\n"), "{}", w.seen.settings);
        assert_eq!(w.live.text["said"], "เพิ่ม erp แล้ว เปิดที่ http://erp.home.arpa/");
        assert_eq!(w.live.chosen("sites").map(|r| r.id.as_str()), Some("erp"));
        // a name another site has: refused, nothing written
        let before = w.seen.settings.clone();
        WebEvents::new_site(&mut w, FORM.get("new").unwrap());
        w.live.edits.insert("name".into(), phai_surface::edit::Edit::new("intranet"));
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        assert_eq!(w.seen.settings, before);
        assert!(w.live.text["said"].contains("ซ้ำ"), "{}", w.live.text["said"]);
    }

    /// ว4: HTTPS only, ticked for a site, is written as `https = only`, shown ticked when the site
    /// is chosen again and not for another; unticked, the line goes.
    #[test]
    fn https_only_ticked() {
        let mut w = example();
        let pick = |w: &mut Web, id: &str| {
            let i = w.live.lists["sites"].rows.iter().position(|r| r.id == id).unwrap();
            w.live.lists.get_mut("sites").unwrap().chosen = Some(i);
            w.chose("sites", i);
        };
        pick(&mut w, "intranet");
        assert!(!w.live.checked.contains("https_only"));
        w.live.checked.insert("https_only".into());
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.seen.settings.contains("[site intranet]\nname = intranet\nfolder = /srv/web/intranet\nhttps = only\n"), "{}", w.seen.settings);
        assert!(w.live.lists["sites"].rows.iter().any(|r| r.id == "intranet" && r.more.contains("https://intranet.home.arpa/")), "the row gives its HTTPS address");
        assert_eq!(w.seen.settings.matches("[site ").count(), 4, "changed, not added: {}", w.seen.settings);
        pick(&mut w, "wiki");
        assert!(!w.live.checked.contains("https_only"));
        pick(&mut w, "intranet");
        assert!(w.live.checked.contains("https_only"));
        w.live.checked.remove("https_only");
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(!w.seen.settings.contains("https"), "{}", w.seen.settings);
    }

    /// ว3: PHP ticked for a folder site is written as `php = yes` and shown again; for a site that
    /// passes requests on the box is off and nothing is written.
    #[test]
    fn php_ticked_for_a_folder_site() {
        let mut w = example();
        let pick = |w: &mut Web, id: &str| {
            let i = w.live.lists["sites"].rows.iter().position(|r| r.id == id).unwrap();
            w.live.lists.get_mut("sites").unwrap().chosen = Some(i);
            w.chose("sites", i);
        };
        pick(&mut w, "intranet");
        assert!(!w.live.checked.contains("php") && !w.live.off.contains("php"));
        w.live.checked.insert("php".into());
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.seen.settings.contains("[site intranet]\nname = intranet\nfolder = /srv/web/intranet\nphp = yes\n"), "{}", w.seen.settings);
        pick(&mut w, "wiki");
        assert!(!w.live.checked.contains("php"));
        pick(&mut w, "intranet");
        assert!(w.live.checked.contains("php"));
        assert!(w.live.lists["sites"].rows.iter().any(|r| r.id == "intranet" && r.more.contains("/srv/web/intranet · PHP")), "the row says PHP");
        pick(&mut w, "desk");
        assert!(w.live.off.contains("php"), "a site that passes on has no PHP");
        w.live.checked.insert("php".into());
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        let desk = w.seen.settings.split("[site desk]").nth(1).unwrap().split("[site").next().unwrap();
        assert!(!desk.contains("php"), "{desk}");
    }

    #[test]
    fn a_site_is_changed_stopped_and_removed() {
        let mut w = example();
        // the path site: typed with its slash, a folder of its own
        w.live.lists.get_mut("sites").unwrap().chosen = Some(1);
        Program::chose(&mut w, "sites", 1);
        assert_eq!((w.live.chosen_index("kind"), w.text("name").as_str()), (Some(1), "wiki"));
        assert_eq!(w.live.text["l_name"], "ทาง");
        w.live.edits.insert("name".into(), phai_surface::edit::Edit::new("/Docs/"));
        w.live.edits.insert("folder".into(), phai_surface::edit::Edit::new("/mnt/data/docs"));
        WebEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.seen.settings.contains("[site wiki]\npath = /docs\nfolder = /mnt/data/docs\n"), "{}", w.seen.settings);
        WebEvents::pause(&mut w, FORM.get("pause").unwrap());
        assert!(w.seen.settings.contains("folder = /mnt/data/docs\non = no\n"));
        assert_eq!(w.live.text["pause"], "เริ่ม");
        assert!(w.live.off.contains("open"));
        // removed only on the second press
        WebEvents::remove(&mut w, FORM.get("remove").unwrap());
        assert!(w.seen.settings.contains("[site wiki]"));
        assert_eq!(w.live.text["remove"], "ยืนยันลบ");
        WebEvents::remove(&mut w, FORM.get("remove").unwrap());
        assert!(!w.seen.settings.contains("[site wiki]"));
        assert!(w.seen.settings.contains("[site intranet]") && w.seen.settings.contains("[site photos]") && w.seen.settings.starts_with("# the office's sites"));
    }

    #[test]
    fn what_is_typed_is_checked() {
        let s = parsed(&Seen::example(0).settings).unwrap();
        assert_eq!(typed(&s, 0, " Intranet2 ", "", None).unwrap().folder, "/srv/web/intranet2");
        assert!(typed(&s, 0, "", "", None).is_err());
        assert!(typed(&s, 0, "อินทราเน็ต", "", None).unwrap_err().contains("ใช้ไม่ได้"));
        assert!(typed(&s, 1, "phai", "", None).unwrap_err().contains("หน้าจัดการเครื่อง"));
        assert!(typed(&s, 1, "a/b", "", None).is_err());
        assert!(typed(&s, 0, "x", "/etc/www", None).unwrap_err().contains("ไม่ใช่โฟลเดอร์ของระบบ"));
        // the first page: an id of its own; a taken id gets a number
        assert_eq!(typed(&s, 2, "ignored", "", None).unwrap(), Site { id: "home".into(), kind: Kind::Home, folder: "/srv/web/home".into(), pass: None, on: true, https_only: false, php: false });
        assert_eq!(typed(&s, 0, "intranet.example.com", "", None).unwrap().id, "intranet-2");
        // a site changed keeps its id and whether it is on
        let photos = typed(&s, 0, "pics", "", Some("photos")).unwrap();
        assert_eq!((photos.id.as_str(), photos.on, photos.folder.as_str()), ("photos", false, "/srv/web/photos"));
    }

    #[test]
    fn the_state_in_words() {
        let st = phai_sys::parse_status("state = waiting\nreason = port 80: Address in use\n");
        assert_eq!(state_words(true, Some(&st)), "รอพอร์ต 80 ว่าง (port 80: Address in use)");
        assert!(state_words(false, None).starts_with("ปิดอยู่"));
        assert_eq!(state_words(true, None), "เปิดแล้ว กำลังเริ่มทำงาน…");
        // a file made by hand with a mistake: the window says the line, in Thai
        let w = Web::new(Seen { settings: "[site a]\nname = a\n".into(), ..Seen::example(0) }, false);
        assert!(w.live.text["state"].contains("บรรทัด 1") && w.live.text["state"].contains("โฟลเดอร์"), "{}", w.live.text["state"]);
        assert_eq!(size(1536), "1 KB");
        assert_eq!(size(3 << 20), "3.0 MB");
    }
}
