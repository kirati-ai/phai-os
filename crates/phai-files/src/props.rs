//! Props: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in props_ui.rs, which Phai Studio writes from props.phf.
//!
//! คุณสมบัติ, as Windows' Properties window (General): `phai-files --properties PATH...`, a window
//! of its own. One thing: its name (ตกลง renames it), kind, place, size and size on disk (a
//! folder counted on its own thread, saying how far it has got), what it holds, its dates;
//! อ่านอย่างเดียว (no one may write it: the write bits taken away) and ซ่อน (a dot before its name,
//! as Linux hides). Many things: how many, of which kinds, their size together.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use crate::fsys;
use crate::props_ui::{clicked, PropsEvents, FORM};
use phai_ui::drawn::{Order, Program};
use phai_surface::{Control, Dialog, Edit, Form, Live};

/// What a folder holds, counted: bytes, bytes on disk, files, folders; and whether it is done.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Count {
    pub bytes: u64,
    pub disk: u64,
    pub files: u64,
    pub folders: u64,
    pub done: bool,
}

/// Counts what `paths` hold, telling `tx` every few thousand things (links not followed: a
/// loop cannot trap it); `stop` set: it stops.
pub fn count(paths: &[PathBuf], tx: &std::sync::mpsc::Sender<Count>, stop: &AtomicBool) {
    let mut c = Count::default();
    let mut stack: Vec<(PathBuf, bool)> = paths.iter().map(|p| (p.clone(), true)).collect();
    let mut seen = 0u64;
    while let Some((p, top)) = stack.pop() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if m.is_dir() {
            if !top {
                c.folders += 1;
            }
            if let Ok(rd) = std::fs::read_dir(&p) {
                stack.extend(rd.flatten().map(|d| (d.path(), false)));
            }
        } else {
            c.files += 1;
            c.bytes += m.len();
            c.disk += on_disk(&m);
        }
        seen += 1;
        if seen % 2000 == 0 {
            let _ = tx.send(c);
        }
    }
    c.done = true;
    let _ = tx.send(c);
}

/// The bytes a file takes on its disk (its blocks; where they cannot be known, its size rounded
/// up to 4 KiB).
fn on_disk(m: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        m.blocks() * 512
    }
    #[cfg(not(unix))]
    {
        m.len().div_ceil(4096) * 4096
    }
}

pub struct Props {
    live: Live,
    paths: Vec<PathBuf>,
    counting: Option<(Receiver<Count>, Arc<AtomicBool>)>,
    order: Option<Order>,
    /// The states the window opened with (what ตกลง and นำไปใช้ change from).
    was_readonly: bool,
    was_hidden: bool,
}

fn set(live: &mut Live, id: &str, on: bool) {
    if on {
        live.checked.insert(id.into());
    } else {
        live.checked.remove(id);
    }
}

fn readonly(p: &Path) -> bool {
    std::fs::metadata(p).map(|m| m.permissions().readonly()).unwrap_or(false)
}

impl Props {
    pub fn open(paths: Vec<PathBuf>) -> Props {
        let mut live = Live::default();
        live.css = crate::props_ui::sheet();
        let mut p = Props { live, paths, counting: None, order: None, was_readonly: false, was_hidden: false };
        p.fill();
        p
    }

    /// Every line of the window from the things as they are now.
    fn fill(&mut self) {
        let one = self.paths.len() == 1;
        let first = self.paths.first().cloned().unwrap_or_default();
        let entries: Vec<fsys::Entry> = self.paths.iter().filter_map(|p| fsys::entry(p).ok()).collect();
        let name = if one { first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| first.display().to_string()) } else { format!("{} รายการ", self.paths.len()) };
        self.live.edits.insert("name".into(), Edit::new(&name));
        if !one {
            self.live.off.insert("name".into());
        }
        let icon = match entries.as_slice() {
            [e] => e.kind().icon,
            _ => "files",
        };
        let px = (48.0 * phai_ui::drawn::scale()).round() as usize;
        if let Some((argb, w, h)) = phai_display::app_icon(icon, px) {
            let rgba: Vec<u8> = argb
                .iter()
                .flat_map(|&p| {
                    let a = (p >> 24) as u8;
                    let un = |c: u32| if a == 0 { 0 } else { ((c & 0xFF) * 255 / a as u32).min(255) as u8 };
                    [un(p >> 16), un(p >> 8), un(p), a]
                })
                .collect();
            self.live.set_image("icon", w, h, rgba);
        }
        let kinds = {
            let mut k: Vec<&str> = entries.iter().map(|e| e.kind().words).collect();
            k.sort();
            k.dedup();
            k
        };
        self.live.set_text("v_type", if kinds.len() == 1 { kinds[0].to_string() } else { "หลายชนิด".to_string() });
        let parent = first.parent().map(|p| p.display().to_string()).unwrap_or_default();
        self.live.set_text("v_where", parent);
        let any_dir = entries.iter().any(|e| e.dir);
        if any_dir {
            self.live.set_text("v_size", "กำลังนับ…");
            self.live.set_text("v_disk", "กำลังนับ…");
            self.live.set_text("v_holds", "กำลังนับ…");
            let (tx, rx) = std::sync::mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let (s, paths) = (stop.clone(), self.paths.clone());
            std::thread::spawn(move || count(&paths, &tx, &s));
            self.counting = Some((rx, stop));
        } else {
            let bytes: u64 = entries.iter().map(|e| e.size).sum();
            let disk: u64 = self.paths.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| on_disk(&m)).sum();
            self.live.set_text("v_size", format!("{} ({} ไบต์)", fsys::size_words(bytes), group(bytes)));
            self.live.set_text("v_disk", format!("{} ({} ไบต์)", fsys::size_words(disk), group(disk)));
            self.live.set_text("v_holds", format!("{} ไฟล์", entries.len()));
            if one {
                self.live.hidden.insert("k_holds".into());
                self.live.hidden.insert("v_holds".into());
            }
        }
        let time = |f: &dyn Fn(&std::fs::Metadata) -> std::io::Result<std::time::SystemTime>| -> String {
            std::fs::metadata(&first).and_then(|m| f(&m)).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| fsys::date_words(d.as_secs() as i64)).unwrap_or_else(|| "-".into())
        };
        self.live.set_text("v_made", if one { time(&|m| m.created()) } else { "-".into() });
        self.live.set_text("v_changed", if one { time(&|m| m.modified()) } else { "-".into() });
        self.live.set_text("v_opened", if one { time(&|m| m.accessed()) } else { "-".into() });
        self.was_readonly = !self.paths.is_empty() && self.paths.iter().all(|p| readonly(p));
        self.was_hidden = !self.paths.is_empty() && entries.iter().all(|e| e.hidden);
        set(&mut self.live, "readonly", self.was_readonly);
        set(&mut self.live, "hidden", self.was_hidden);
    }

    /// The changes made in the window, done: a new name, read-only, hidden. Each error said.
    fn apply_changes(&mut self) -> bool {
        let mut errors = vec![];
        // read-only: every write bit off, or the owner's back on
        let ro = self.live.checked.contains("readonly");
        if ro != self.was_readonly {
            for p in &self.paths {
                if let Ok(m) = std::fs::metadata(p) {
                    let mut perm = m.permissions();
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let mode = perm.mode();
                        perm.set_mode(if ro { mode & !0o222 } else { mode | 0o200 });
                    }
                    #[cfg(not(unix))]
                    perm.set_readonly(ro);
                    if let Err(e) = std::fs::set_permissions(p, perm) {
                        errors.push(format!("{}: {}", p.display(), fsys::thai_error(&e)));
                    }
                }
            }
            self.was_readonly = ro;
        }
        // a new name, and hidden: a dot before the name (as Linux hides)
        let hide = self.live.checked.contains("hidden");
        let typed = self.live.edits.get("name").map(|e| e.text.trim().to_string()).unwrap_or_default();
        let mut moved = vec![];
        for p in &self.paths {
            let old = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut new = if self.paths.len() == 1 { typed.clone() } else { old.clone() };
            if hide && !new.starts_with('.') {
                new = format!(".{new}");
            } else if !hide && hide != self.was_hidden {
                new = new.trim_start_matches('.').to_string();
            }
            if new == old {
                moved.push(p.clone());
                continue;
            }
            if let Err(why) = fsys::check_name(&new) {
                errors.push(format!("{new}: {why}"));
                moved.push(p.clone());
                continue;
            }
            let to = p.with_file_name(&new);
            if std::fs::symlink_metadata(&to).is_ok() {
                errors.push(format!("มี “{new}” อยู่แล้ว"));
                moved.push(p.clone());
                continue;
            }
            match std::fs::rename(p, &to) {
                Ok(()) => moved.push(to),
                Err(e) => {
                    errors.push(format!("{old}: {}", fsys::thai_error(&e)));
                    moved.push(p.clone());
                }
            }
        }
        self.paths = moved;
        self.was_hidden = hide;
        if !errors.is_empty() {
            self.live.dialog = Some(Dialog::alert("เปลี่ยนไม่ได้บางอย่าง", &errors.join("\n"), "ตกลง"));
            return false;
        }
        true
    }
}

/// A number with its thousands apart (14,328,673).
pub fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl PropsEvents for Props {
    fn ok(&mut self, _sender: &Control) {
        if self.apply_changes() {
            self.order = Some(Order::Close);
        }
    }

    fn cancel(&mut self, _sender: &Control) {
        self.order = Some(Order::Close);
    }

    fn apply(&mut self, _sender: &Control) {
        self.apply_changes();
    }
}

impl Program for Props {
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
    fn key(&mut self, k: phai_ui::drawn::Key) {
        match k {
            phai_ui::drawn::Key::Enter => self.ok(&FORM.controls[0]),
            phai_ui::drawn::Key::Escape => self.order = Some(Order::Close),
            _ => {}
        }
    }
    fn tick(&mut self) -> bool {
        let Some((rx, _)) = &self.counting else { return false };
        let mut last = None;
        while let Ok(c) = rx.try_recv() {
            last = Some(c);
        }
        let Some(c) = last else { return false };
        let dots = if c.done { "" } else { " …" };
        self.live.set_text("v_size", format!("{} ({} ไบต์){dots}", fsys::size_words(c.bytes), group(c.bytes)));
        self.live.set_text("v_disk", format!("{} ({} ไบต์){dots}", fsys::size_words(c.disk), group(c.disk)));
        self.live.set_text("v_holds", format!("{} ไฟล์ {} โฟลเดอร์{dots}", group(c.files), group(c.folders)));
        if c.done {
            self.counting = None;
        }
        true
    }
    fn busy(&self) -> bool {
        self.counting.is_some()
    }
    fn order(&mut self) -> Option<Order> {
        self.order.take()
    }
    fn closing(&mut self) {
        if let Some((_, stop)) = &self.counting {
            stop.store(true, Ordering::Relaxed);
        }
    }
    fn title(&self) -> Option<String> {
        Some(match self.paths.as_slice() {
            [p] => format!("คุณสมบัติของ {}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            v => format!("คุณสมบัติของ {} รายการ", v.len()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_counted_renamed_and_hidden() {
        let d = std::env::temp_dir().join(format!("phai-files-props-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("งาน/ย่อย")).unwrap();
        std::fs::write(d.join("งาน/a.txt"), vec![1u8; 5000]).unwrap();
        std::fs::write(d.join("งาน/ย่อย/b.txt"), vec![1u8; 3000]).unwrap();
        let mut p = Props::open(vec![d.join("งาน")]);
        while p.counting.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            p.tick();
        }
        assert_eq!(p.live.text["v_holds"], "2 ไฟล์ 1 โฟลเดอร์");
        assert!(p.live.text["v_size"].contains("8,000 ไบต์"), "{}", p.live.text["v_size"]);
        assert_eq!(p.live.text["v_type"], "โฟลเดอร์");
        // renamed and hidden with ตกลง
        p.live.edits.get_mut("name").unwrap().text = "งานใหม่".into();
        p.live.checked.insert("hidden".into());
        p.ok(&FORM.controls[0]);
        assert!(d.join(".งานใหม่").is_dir(), "renamed, a dot before it");
        assert_eq!(p.order(), Some(Order::Close));
        assert_eq!(group(14_328_673), "14,328,673");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
