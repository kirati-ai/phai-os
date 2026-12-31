//! Props: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in props_ui.rs, which Phai Studio writes from props.phf.
//!
//! คุณสมบัติ, as Windows' Properties window (General): `phai-files --properties PATH...`, a window
//! of its own. One thing: its name (ตกลง renames it), kind, place, size and size on disk (a
//! folder counted on its own thread, saying how far it has got), what it holds, its dates;
//! อ่านอย่างเดียว (no one may write it: the write bits taken away) and ซ่อน (a dot before its name,
//! as Linux hides). Many things: how many, of which kinds, their size together.
//!
//! สิทธิ์ (the owner, 2026-12-15, Windows' Security tab in plain words): whose it is, its Linux bits
//! (rwxr-x---, the number, + when it has an ACL), a list of who may do what in words (the owner, its
//! group, each person and group of its ACL, the people of the machine, everyone else, root), and for a
//! folder of the person's own home the people of the machine's choice (ไม่ให้เห็น / ดูได้ / ดูและแก้ได้),
//! done as ไฟล์ไผ่'s right button does it (phai_sys::share), on its own thread, saying how far it is.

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

/// The page switch's words, in order.
const PAGES: [&str; 2] = ["ทั่วไป", "สิทธิ์"];
/// The สิทธิ์ page's controls (the rest but the buttons and the switch are ทั่วไป's).
const RIGHTS: [&str; 9] = ["k_owner", "v_owner", "k_bits", "v_bits", "k_who", "who", "k_people", "people", "n_people"];
/// The people of the machine's choices, as share::Level's order.
const PEOPLE: [&str; 3] = ["ไม่ให้เห็น", "ดูได้", "ดูและแก้ได้"];

/// What `perm` (r 4, w 2, x 1) lets someone do with a folder or a file, in words people read.
pub fn can_words(perm: u16, dir: bool) -> String {
    let (r, w, x) = (perm & 4 != 0, perm & 2 != 0, perm & 1 != 0);
    if dir {
        match (r, w, x) {
            (true, true, true) => "ดูและแก้ได้",
            (true, _, true) => "ดูได้",
            (false, _, true) => "ผ่านเข้าไปได้ แต่ไม่เห็นข้างใน",
            (true, _, false) => "เห็นแต่ชื่อ เปิดไม่ได้",
            _ => "เข้าไม่ได้",
        }
        .to_string()
    } else {
        let base = match (r, w) {
            (true, true) => "อ่านและแก้ได้",
            (true, false) => "อ่านได้",
            (false, true) => "แก้ได้ แต่อ่านไม่ได้",
            _ => "เปิดไม่ได้",
        };
        if x && r { format!("{base} และรันได้") } else { base.to_string() }
    }
}

/// The Linux bits as `ls -l` shows them, the number after (rwxr-x--- (750)), + when an ACL adds to them.
pub fn bits_words(mode: u32, acl: bool) -> String {
    let mut s = String::new();
    for shift in [6, 3, 0] {
        let b = (mode >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    format!("{s}{} ({:03o})", if acl { "+" } else { "" }, mode & 0o777)
}

/// Who may do what with a thing of `mode` (`dir` a folder), owned by `owner` and group `group`, with
/// its ACL's entries (empty: none): a row each, in words. `user` and `group_name` name the ids of the
/// ACL; `people` is the people of the machine's group (named so, not by its group name).
pub fn rights(mode: u32, dir: bool, owner: &str, group: &str, acl: &[phai_sys::acl::Entry], user: &dyn Fn(u32) -> String, group_name: &dyn Fn(u32) -> String, people: Option<u32>) -> Vec<(String, String)> {
    use phai_sys::acl::{GROUP, GROUP_OBJ, MASK, USER};
    let mask = acl.iter().find(|e| e.tag == MASK).map(|e| e.perm).unwrap_or(7);
    let mut rows = vec![(format!("{owner} (เจ้าของ)"), can_words(((mode >> 6) & 7) as u16, dir))];
    for e in acl.iter().filter(|e| e.tag == USER) {
        rows.push((user(e.id), can_words(e.perm & mask, dir)));
    }
    let own_group = acl.iter().find(|e| e.tag == GROUP_OBJ).map(|e| e.perm & mask).unwrap_or(((mode >> 3) & 7) as u16);
    rows.push((format!("กลุ่ม {group}"), can_words(own_group, dir)));
    for e in acl.iter().filter(|e| e.tag == GROUP) {
        let who = if Some(e.id) == people { "คนในเครื่อง".to_string() } else { format!("กลุ่ม {}", group_name(e.id)) };
        rows.push((who, can_words(e.perm & mask, dir)));
    }
    rows.push(("คนอื่นทั้งหมด".into(), can_words((mode & 7) as u16, dir)));
    rows.push(("ผู้ดูแลเครื่อง (root)".into(), "ทำได้ทุกอย่าง".into()));
    rows
}

/// A person's words from /etc/passwd's text by uid: their full name and login (สมชาย ใจดี (somchai)),
/// the login alone when there is no full name, the number when there is no such person.
pub fn person_words(passwd: &str, uid: u32) -> String {
    passwd
        .lines()
        .map(|l| l.split(':').collect::<Vec<_>>())
        .find(|f| f.len() > 4 && f[2] == uid.to_string())
        .map(|f| {
            let full = f[4].split(',').next().unwrap_or("").trim();
            if full.is_empty() || full == f[0] { f[0].to_string() } else { format!("{full} ({})", f[0]) }
        })
        .unwrap_or_else(|| format!("หมายเลข {uid}"))
}

/// A group's name from /etc/group's text by gid, the number when there is none.
pub fn group_words(group: &str, gid: u32) -> String {
    group.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() > 2 && f[2] == gid.to_string()).map(|f| f[0].to_string()).unwrap_or_else(|| format!("หมายเลข {gid}"))
}

pub struct Props {
    live: Live,
    paths: Vec<PathBuf>,
    counting: Option<(Receiver<Count>, Arc<AtomicBool>)>,
    order: Option<Order>,
    /// The states the window opened with (what ตกลง and นำไปใช้ change from).
    was_readonly: bool,
    was_hidden: bool,
    /// ทั่วไป's rows hidden for what is shown (what a file holds).
    general_hidden: Vec<&'static str>,
    /// The people of the machine's choice as it is on the disk (None: not this person's to choose).
    was_people: Option<usize>,
    /// The people of the machine's change being done: its news, and whether ตกลง closes the window after.
    sharing: Option<(Receiver<Result<String, String>>, bool)>,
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
        let mut p = Props { live, paths, counting: None, order: None, was_readonly: false, was_hidden: false, general_hidden: vec![], was_people: None, sharing: None };
        p.live.set_items("page", PAGES.iter().map(|s| s.to_string()).collect());
        p.live.choose("page", Some(0));
        p.live.set_items("people", PEOPLE.iter().map(|s| s.to_string()).collect());
        p.fill();
        p.fill_rights();
        p.show_page(0);
        p
    }

    /// The window opened at page `n` (`--tab`).
    pub fn start_on(&mut self, n: usize) {
        let n = n.min(PAGES.len() - 1);
        self.live.choose("page", Some(n));
        self.show_page(n);
    }

    /// Page `n` shown (0 ทั่วไป, 1 สิทธิ์), the other's controls hidden.
    fn show_page(&mut self, n: usize) {
        let keep = ["page", "ok", "cancel", "apply"];
        for c in FORM.controls {
            let rights = RIGHTS.contains(&c.id);
            let hide = !keep.contains(&c.id) && (rights != (n == 1) || (n == 0 && self.general_hidden.contains(&c.id)) || (n == 1 && self.was_people.is_none() && matches!(c.id, "k_people" | "people")));
            if hide {
                self.live.hidden.insert(c.id.into());
            } else {
                self.live.hidden.remove(c.id);
            }
        }
        // the keyboard stays on a control that is shown
        if self.live.focus.as_deref().is_some_and(|f| self.live.hidden.contains(f)) {
            self.live.focus = None;
        }
    }

    /// The สิทธิ์ page from the thing as it is now (the first, when there are many).
    fn fill_rights(&mut self) {
        let first = self.paths.first().cloned().unwrap_or_default();
        let one = self.paths.len() == 1;
        #[cfg(unix)]
        let (mode, uid, gid, dir) = {
            use std::os::unix::fs::MetadataExt;
            match std::fs::symlink_metadata(&first) {
                Ok(m) => (m.mode(), m.uid(), m.gid(), m.is_dir()),
                Err(_) => (0, 0, 0, false),
            }
        };
        #[cfg(not(unix))]
        let (mode, uid, gid, dir) = (0o700u32, 0u32, 0u32, first.is_dir());
        #[cfg(unix)]
        let acl = phai_sys::acl::get(&first, phai_sys::acl::ACCESS).ok().flatten().unwrap_or_default();
        #[cfg(not(unix))]
        let acl: Vec<phai_sys::acl::Entry> = vec![];
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
        let owner = person_words(&passwd, uid);
        self.live.set_text("v_owner", if one { owner.clone() } else { format!("{owner} (รายการแรก)") });
        let extra = acl.iter().any(|e| matches!(e.tag, phai_sys::acl::USER | phai_sys::acl::GROUP));
        self.live.set_text("v_bits", bits_words(mode, extra));
        let rows = rights(mode, dir, &owner, &group_words(&groups, gid), &acl, &|u| person_words(&passwd, u), &|g| group_words(&groups, g), fsys::people_gid());
        let mut l = phai_surface::List::new(rows.into_iter().enumerate().map(|(i, (who, can))| phai_surface::Row::new(i.to_string(), who).cells([can])).collect());
        l.view = phai_surface::View::Details;
        l.columns = vec![phai_surface::Column::new("ใคร", 0), phai_surface::Column::new("ทำอะไรได้", 190)];
        self.live.lists.insert("who".into(), l);
        // the people of the machine: a folder of the person's own home only
        self.was_people = if one && fsys::may_open_to_people(&first) { fsys::people_level(&first).map(|l| l as usize) } else { None };
        match self.was_people {
            Some(i) => {
                self.live.choose("people", Some(i));
                self.live.set_text("n_people", "คือทุกคนที่มีบัญชีในเครื่องนี้ เปลี่ยนแล้วกด นำไปใช้ ของข้างในเปลี่ยนตามทั้งหมด");
            }
            None if dir && fsys::people_gid().is_some() => self.live.set_text("n_people", "ให้คนในเครื่องเห็นได้เฉพาะโฟลเดอร์ในบ้านของคุณเอง"),
            None => self.live.set_text("n_people", ""),
        }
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
                self.general_hidden = vec!["k_holds", "v_holds"];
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
        self.share_people();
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

impl Props {
    /// The people of the machine's choice, when it was changed: done on a thread of its own (a big
    /// folder takes a while), its news in the line under it; true when it started.
    fn share_people(&mut self) -> bool {
        let chosen = self.live.combos.get("people").and_then(|c| c.chosen);
        let (Some(was), Some(now)) = (self.was_people, chosen) else { return false };
        if was == now || self.sharing.is_some() {
            return false;
        }
        let level = [phai_sys::share::Level::Hide, phai_sys::share::Level::View, phai_sys::share::Level::Edit][now.min(2)];
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = self.paths[0].clone();
        self.live.set_text("n_people", format!("กำลังเปลี่ยนเป็น “{}” โปรดรอสักครู่…", PEOPLE[now]));
        self.live.off.insert("people".into());
        std::thread::spawn(move || {
            #[cfg(not(unix))]
            let _ = (&dir, &level);
            let said = match (fsys::my_home(), fsys::people_gid()) {
                #[cfg(unix)]
                (Some(home), Some(gid)) => {
                    let stop = AtomicBool::new(false);
                    match phai_sys::share::apply(&home, gid, &dir, level, &stop, &mut |_| {}) {
                        Ok(d) if d.failed.is_empty() => Ok(format!("เปลี่ยนแล้ว {} รายการ", group(d.items))),
                        Ok(d) => Err(format!("เปลี่ยนแล้ว {} รายการ แต่ {} รายการเปลี่ยนไม่ได้ เพราะไม่ใช่ของคุณ", group(d.items), group(d.failed.len() as u64))),
                        Err(e) if e.raw_os_error() == Some(95) => Err("ดิสก์นี้ไม่รองรับการให้สิทธิ์ ลองย้ายไปไว้ในดิสก์หลัก".into()),
                        Err(e) => Err(format!("เปลี่ยนไม่ได้: {}", fsys::thai_error(&e))),
                    }
                }
                _ => Err("เครื่องนี้ยังไม่มีกลุ่มคนในเครื่อง ลองออกจากระบบแล้วเข้าใหม่".into()),
            };
            let _ = tx.send(said);
        });
        self.sharing = Some((rx, false));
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
    fn page(&mut self, _sender: &Control) {
        let n = self.live.combos.get("page").and_then(|c| c.chosen).unwrap_or(0);
        self.show_page(n);
    }

    fn people(&mut self, _sender: &Control) {
        let now = self.live.combos.get("people").and_then(|c| c.chosen);
        if now.is_some() && now != self.was_people {
            self.live.set_text("n_people", "กด นำไปใช้ หรือ ตกลง เพื่อเปลี่ยน");
        }
    }

    fn ok(&mut self, _sender: &Control) {
        if self.apply_changes() {
            // the people's change still being done: the window closes when it is
            match self.sharing.as_mut() {
                Some(s) => s.1 = true,
                None => self.order = Some(Order::Close),
            }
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

    fn one_size(&self) -> bool {
        crate::props_ui::ONE_SIZE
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
        if let Some((rx, close)) = &self.sharing {
            if let Ok(said) = rx.try_recv() {
                let close = *close;
                self.sharing = None;
                self.live.off.remove("people");
                let ok = said.is_ok();
                self.fill_rights();
                self.live.set_text("n_people", said.unwrap_or_else(|e| e));
                if close && ok {
                    self.order = Some(Order::Close);
                }
                return true;
            }
        }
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
        self.counting.is_some() || self.sharing.is_some()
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
        // the pages: ทั่วไป's rows hidden on สิทธิ์ and back
        p.live.choose("page", Some(1));
        p.page(&FORM.controls[0]);
        assert!(p.live.hidden.contains("v_size") && !p.live.hidden.contains("who"));
        p.live.choose("page", Some(0));
        p.page(&FORM.controls[0]);
        assert!(!p.live.hidden.contains("v_size") && p.live.hidden.contains("who"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod rights_tests {
    use super::*;
    use phai_sys::acl::{Entry, GROUP, GROUP_OBJ, MASK, OTHER, USER_OBJ};

    #[test]
    fn who_may_do_what_in_words() {
        assert_eq!(can_words(7, true), "ดูและแก้ได้");
        assert_eq!(can_words(5, true), "ดูได้");
        assert_eq!(can_words(1, true), "ผ่านเข้าไปได้ แต่ไม่เห็นข้างใน");
        assert_eq!(can_words(0, true), "เข้าไม่ได้");
        assert_eq!(can_words(6, false), "อ่านและแก้ได้");
        assert_eq!(can_words(5, false), "อ่านได้ และรันได้");
        assert_eq!(bits_words(0o40750, false), "rwxr-x--- (750)");
        assert_eq!(bits_words(0o700, true), "rwx------+ (700)");
        let passwd = "root:x:0:0:root:/root:/bin/sh\nsomchai:x:1001:1001:สมชาย ใจดี,,,:/home/somchai:/bin/sh\nann:x:1002:1002::/home/ann:/bin/sh\n";
        assert_eq!(person_words(passwd, 1001), "สมชาย ใจดี (somchai)");
        assert_eq!(person_words(passwd, 1002), "ann");
        assert_eq!(person_words(passwd, 7), "หมายเลข 7");
        assert_eq!(group_words("phai-people:x:106:\n", 106), "phai-people");
        // a folder opened to the people to look at (r-x, masked to r-x), and a group masked down
        let acl = [
            Entry { tag: USER_OBJ, id: u32::MAX, perm: 7 },
            Entry { tag: GROUP_OBJ, id: u32::MAX, perm: 0 },
            Entry { tag: GROUP, id: 106, perm: 5 },
            Entry { tag: GROUP, id: 50, perm: 7 },
            Entry { tag: MASK, id: u32::MAX, perm: 5 },
            Entry { tag: OTHER, id: u32::MAX, perm: 0 },
        ];
        let rows = rights(0o750, true, "สมชาย ใจดี (somchai)", "somchai", &acl, &|u| format!("u{u}"), &|g| format!("g{g}"), Some(106));
        let words: Vec<String> = rows.iter().map(|(w, c)| format!("{w}: {c}")).collect();
        assert_eq!(
            words,
            [
                "สมชาย ใจดี (somchai) (เจ้าของ): ดูและแก้ได้",
                "กลุ่ม somchai: เข้าไม่ได้",
                "คนในเครื่อง: ดูได้",
                "กลุ่ม g50: ดูได้",
                "คนอื่นทั้งหมด: เข้าไม่ได้",
                "ผู้ดูแลเครื่อง (root): ทำได้ทุกอย่าง",
            ]
        );
    }
}
