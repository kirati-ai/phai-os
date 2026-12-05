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
use phai_app::Program;
use phai_surface::{Control, Form, Live, Painter, Rect, DIM, EMERALD, TEXT};

/// Phai's own programs: (file, Thai name, what it is).
pub const PROGRAMS: [(&str, &str, &str); 9] = [
    ("phai-display", "หน้าจอและหน้าต่าง", "display server และเดสก์ท็อปของไผ่"),
    ("phai", "คำสั่งไผ่", "status backup restore update"),
    ("phai-install", "ตัวติดตั้ง", "ลงระบบจากแผ่นลงดิสก์"),
    ("phai-calc", "เครื่องคิดเลข", "ออกแบบด้วย Phai Studio"),
    ("phai-notes", "สมุดจด", "ออกแบบด้วย Phai Studio"),
    ("phai-view", "ดูรูป", "PNG และ JPEG อ่านเองจากสเปก"),
    ("phai-help", "คู่มือ", "ภาษาไทย อ่านได้ไม่ต้องมีเน็ต"),
    ("phai-center", "ศูนย์โปรแกรม", "โปรแกรมในเครื่องและอัปเดต"),
    ("phaid", "ตัวดูแลเครื่อง", "ทำงานที่ต้องเป็น root"),
];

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

/// The height of one row on the Windows programs' page.
const ROW: i32 = 56;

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
    /// The Windows programs' page: the list, the one chosen, their icons (by path, RGBA).
    pub windows: Vec<WinApp>,
    pub chosen: Option<usize>,
    icons: std::collections::HashMap<String, (usize, usize, Vec<u8>)>,
    /// Where the page was last drawn (for the pointer).
    area: Rect,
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
        let mut c = Center { live: Live::default(), page: 0, system: release(release_text), found: Vec::new(), looked: false, said: String::new(), windows: Vec::new(), chosen: None, icons: Default::default(), area: Rect { x: 0, y: 0, w: 0, h: 0 } };
        c.show(0);
        c
    }

    pub fn show(&mut self, page: usize) {
        self.page = page;
        let id = ["installed", "updates", "windows"][page];
        if page == 2 {
            self.load_windows();
        }
        self.live.check_nav(&FORM, id);
        self.live.set_text("title", FORM.get(id).map(|c| c.text).unwrap_or(""));
        self.buttons();
    }

    /// An update that may be installed: good, this machine's product, newer.
    pub fn ready(&self) -> Option<&Found> {
        self.found.iter().find(|f| matches!(&f.read, Ok((p, v)) if *p == self.system.2 && phai_update::compare_versions(v, &self.system.1).is_gt()))
    }

    /// The Windows programs read again (after one is removed, or when the page opens).
    pub fn load_windows(&mut self) {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        self.windows = windows_apps(&home);
        self.chosen = self.chosen.filter(|i| *i < self.windows.len());
        for a in &self.windows {
            let Some(path) = &a.icon else { continue };
            if self.icons.contains_key(path) {
                continue;
            }
            if let Some(img) = std::fs::read(path).ok().and_then(|b| phai_image::decode(&b).ok()) {
                self.icons.insert(path.clone(), (img.width, img.height, img.rgba));
            }
        }
        self.buttons();
    }

    fn buttons(&mut self) {
        let on_updates = self.page == 1;
        let on_windows = self.page == 2;
        for (id, show) in [("find", on_updates), ("install", on_updates && self.ready().is_some()), ("remove", on_windows && self.chosen.is_some())] {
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

    /// On the Windows programs' page: ↑ and ↓ choose, Delete is ถอนออก.
    fn key(&mut self, k: phai_app::Key) {
        if self.page != 2 || self.windows.is_empty() {
            return;
        }
        let last = self.windows.len() - 1;
        match k {
            phai_app::Key::Down => self.chosen = Some(self.chosen.map_or(0, |i| (i + 1).min(last))),
            phai_app::Key::Up => self.chosen = Some(self.chosen.map_or(0, |i| i.saturating_sub(1))),
            phai_app::Key::Delete if self.chosen.is_some() => {
                if let Some(c) = FORM.get("remove") {
                    CenterEvents::remove(self, c);
                }
                return;
            }
            _ => return,
        }
        self.said.clear();
        self.buttons();
    }

    /// A click on a row of the Windows programs chooses it.
    fn pointer(&mut self, p: phai_app::Pointer) -> bool {
        let phai_app::Pointer::Down(x, y, _) = p else { return false };
        if self.page != 2 {
            return false;
        }
        let Some(r) = FORM.rect(self.area, "page") else { return false };
        if x < r.x || x >= r.x + r.w || y < r.y {
            return false;
        }
        let i = ((y - r.y) / ROW) as usize;
        self.chosen = (i < self.windows.len()).then_some(i);
        self.said.clear();
        self.buttons();
        true
    }

    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        self.area = area;
        let Some(r) = FORM.rect(area, "page") else { return };
        if self.page == 2 {
            self.paint_windows(p, r);
            return;
        }
        let mut y = r.y + 18;
        let row = |p: &mut dyn Painter, y: i32, a: &str, b: &str, ok: bool| {
            p.text(a, 14.0, r.x, y, TEXT, false);
            p.text(b, 13.0, r.x + 200, y, if ok { DIM } else { (251, 205, 120) }, false);
        };
        if self.page == 0 {
            row(p, y, "ระบบ", &self.system.0, true);
            y += 36;
            for (file, th, what) in PROGRAMS {
                let here = Path::new("/usr/local/bin").join(file).exists() || Path::new("/usr/local/sbin").join(file).exists();
                if cfg!(unix) && !here {
                    continue;
                }
                row(p, y, th, &format!("{file} · {what}"), true);
                y += 30;
            }
            let apk = std::fs::read_to_string("/lib/apk/db/installed").map(|t| t.lines().filter(|l| l.starts_with("P:")).count()).unwrap_or(0);
            if apk > 0 {
                y += 8;
                row(p, y, "ซอฟต์แวร์ของ Alpine", &format!("{apk} แพ็กเกจ (ซอฟต์แวร์ฟรี ใต้โปรแกรมของไผ่)"), true);
            }
            return;
        }
        row(p, y, "รุ่นที่ใช้อยู่", &self.system.0, true);
        y += 40;
        if !self.looked {
            p.text("เสียบแฟลชไดรฟ์ที่มีไฟล์อัปเดต (.phu) หรือวางไว้ในดาวน์โหลด แล้วกด หาอัปเดต", 14.0, r.x, y, DIM, false);
            return;
        }
        if self.found.is_empty() {
            p.text("ไม่พบไฟล์อัปเดต (.phu) ในแฟลชไดรฟ์หรือดาวน์โหลด", 14.0, r.x, y, DIM, false);
        }
        for f in &self.found {
            let name = f.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (says, ok) = match &f.read {
                Ok((prod, v)) if *prod != self.system.2 => (format!("ของ Phai {prod} ไม่ใช่ของเครื่องนี้"), false),
                Ok((_, v2)) if !phai_update::compare_versions(v2, &self.system.1).is_gt() => (format!("รุ่น {v2} ไม่ใหม่กว่าที่ใช้อยู่"), false),
                Ok((_, v2)) => (format!("รุ่น {v2} · ลายเซ็นถูกต้อง พร้อมติดตั้ง"), true),
                Err(e) => (format!("ใช้ไม่ได้: {e}"), false),
            };
            p.text(&name, 14.0, r.x, y, if ok { EMERALD } else { TEXT }, ok);
            p.text(&says, 13.0, r.x, y + 20, if ok { DIM } else { (251, 205, 120) }, false);
            y += 48;
        }
        if !self.said.is_empty() {
            let lines = phai_surface::edit::wrap(p, &self.said, 13.0, r.w as f32);
            for (s, e) in lines {
                p.text(&self.said[s..e], 13.0, r.x, y + 8, (251, 205, 120), false);
                y += 22;
            }
        }
    }
}

impl Center {
    fn paint_windows(&mut self, p: &mut dyn Painter, r: Rect) {
        if self.windows.is_empty() {
            p.text("ยังไม่มีโปรแกรมของ Windows ในเครื่อง", 14.0, r.x, r.y + 18, TEXT, false);
            p.text("ดับเบิลคลิกไฟล์ .exe หรือ .msi แล้วกด ติดตั้ง โปรแกรมจะมาอยู่ที่นี่", 13.0, r.x, r.y + 44, DIM, false);
            // what was just done (the last one taken away) still said
            if !self.said.is_empty() {
                p.text(&self.said, 13.0, r.x, r.y + r.h - 12, EMERALD, false);
            }
            return;
        }
        for (i, a) in self.windows.iter().enumerate() {
            let y = r.y + i as i32 * ROW;
            if y + ROW > r.y + r.h - 40 {
                break;
            }
            if self.chosen == Some(i) {
                p.round(Rect { x: r.x - 6, y: y + 2, w: r.w + 6, h: ROW - 4 }, 10.0, &mut |_, _, _| phai_surface::rgba(52, 211, 153, 70));
            }
            let icon = Rect { x: r.x + 4, y: y + 10, w: 36, h: 36 };
            match a.icon.as_ref().and_then(|i| self.icons.get(i)) {
                Some((w, h, rgba)) => p.image(rgba, *w, *h, icon),
                None => p.icon("window", icon.x + 6, icon.y + 6, TEXT),
            }
            p.text(&a.name, 15.0, r.x + 54, y + 26, TEXT, self.chosen == Some(i));
            p.text(&format!("โปรแกรมของ Windows · กล่อง {} · {}", a.boxed, size_words(a.size)), 12.0, r.x + 54, y + 45, DIM, false);
        }
        if !self.said.is_empty() {
            p.text(&self.said, 13.0, r.x, r.y + r.h - 12, EMERALD, false);
        } else if self.chosen.is_none() {
            p.text("คลิกโปรแกรมที่จะถอนออก", 13.0, r.x, r.y + r.h - 12, DIM, false);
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
        c.windows = v;
        c.page = 2;
        c.area = Rect::new(0, 0, 760, 520);
        let r = FORM.rect(c.area, "page").unwrap();
        c.buttons();
        assert!(c.live().hidden.contains("remove"), "nothing chosen yet");
        assert!(Program::pointer(&mut c, phai_app::Pointer::Down(r.x + 50, r.y + ROW + 10, 1)));
        assert_eq!(c.chosen, Some(1));
        assert!(!c.live().hidden.contains("remove"));
        Program::clicked(&mut c, FORM.get("remove").unwrap());
        let d = c.live().dialog.as_ref().expect("asks first");
        assert!(d.message.contains("PuTTY"), "{}", d.message);
        assert_eq!(size_words(3 * 1_048_576), "3 MB");
        // the keyboard does the same: ↑ chooses the first, Delete asks
        c.live_mut().dialog = None;
        Program::key(&mut c, phai_app::Key::Up);
        assert_eq!(c.chosen, Some(0));
        Program::key(&mut c, phai_app::Key::Delete);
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
