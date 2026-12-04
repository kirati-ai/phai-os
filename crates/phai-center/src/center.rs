//! Center: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in center_ui.rs, which Phai Studio writes from center.phf.
//!
//! โปรแกรมในเครื่อง: Phai's own programs on this machine, and how many of Alpine's packages are
//! under them. อัปเดต: Phai's update files (`.phu`, docs/update-format.md) on a flash drive or in
//! Downloads, each read and its signature checked against the machine's keys before it is offered;
//! installing one goes through phaid (`phai update FILE`), which asks for the owner when the
//! person is not.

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
        let mut c = Center { live: Live::default(), page: 0, system: release(release_text), found: Vec::new(), looked: false, said: String::new() };
        c.show(0);
        c
    }

    pub fn show(&mut self, page: usize) {
        self.page = page;
        let id = ["installed", "updates"][page];
        self.live.check_nav(&FORM, id);
        self.live.set_text("title", FORM.get(id).map(|c| c.text).unwrap_or(""));
        self.buttons();
    }

    /// An update that may be installed: good, this machine's product, newer.
    pub fn ready(&self) -> Option<&Found> {
        self.found.iter().find(|f| matches!(&f.read, Ok((p, v)) if *p == self.system.2 && phai_update::compare_versions(v, &self.system.1).is_gt()))
    }

    fn buttons(&mut self) {
        let on_updates = self.page == 1;
        for (id, show) in [("find", on_updates), ("install", on_updates && self.ready().is_some())] {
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
        self.show(if sender.id == "updates" { 1 } else { 0 });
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

    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        let Some(r) = FORM.rect(area, "page") else { return };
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
