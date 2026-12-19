//! Fonts: every family of the machine, each name in its own face, as Windows' Settings > Fonts
//! (`phai-font-manager`, opened from แผงควบคุม > หน้าตา > ฟอนต์). Phai Studio made this file once; it is
//! yours. The form itself is in fonts_ui.rs, which Phai Studio writes from fonts.phf.
//!
//! A search box and มีภาษาไทย narrow the list; the family chosen is shown in its own face beside
//! it; เอาออก takes out a family a person installed (their own at once, the machine's after the
//! owner's password), never the CD's own. The fonts folders are looked at once a second
//! ([`phai_font::system::stamp`]): a font installed or taken out anywhere (ไฟล์, another window,
//! the owner) shows at once. Only the rows in view are drawn, each face read once and let go past
//! phai-display's bound, so a machine of thousands of fonts lists as one of ten.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::fonts_ui::{clicked, FontsEvents, FORM};
use phai_font::install;
use phai_font::system::FontName;
use phai_surface::{Control, Dialog, Form, List, Live, Painter, Rect, Row};
use phai_ui::drawn::{OwnerAnswer, OwnerAsked, Program};

/// Where a family a person may take out is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The person's own folder.
    Mine,
    /// The machine's folder, for everyone (taken out as root).
    Machine,
}

pub struct Fonts {
    live: Live,
    /// Every family of the machine ([`phai_font::system::installed`]).
    pub all: Vec<FontName>,
    /// The families a person installed, by lower-case name, and where.
    pub mine: HashMap<String, Place>,
    /// The folders the families were read from: the person's and the machine's (tests give their own).
    folders: (Option<PathBuf>, PathBuf),
    /// The folders' stamp when the list was read, and when they were last looked at.
    stamp: u64,
    looked: Instant,
    /// The family เอาออก was asked for (the dialog open).
    asked: Option<String>,
    /// A family of the machine's being taken out by the owner (after the password), since when:
    /// the line says when it is gone, or that it was not after a while (the password not given).
    pub taking: Option<(String, Instant)>,
    /// The request to the owner for it, its answers read in each tick.
    owner: Option<OwnerAsked>,
}

impl Fonts {
    pub fn open() -> Fonts {
        Fonts::with_folders(install::person_folder(), PathBuf::from(install::MACHINE))
    }

    /// The list with these folders taken as the person's and the machine's.
    pub fn with_folders(person: Option<PathBuf>, machine: PathBuf) -> Fonts {
        let mut f = Fonts { live: Live { css: crate::fonts_ui::sheet(), ..Live::default() }, all: Vec::new(), mine: HashMap::new(), folders: (person, machine), stamp: 0, looked: Instant::now(), asked: None, taking: None, owner: None };
        f.read();
        f
    }

    /// The machine's families read again, the one chosen kept.
    pub fn read(&mut self) {
        self.stamp = phai_font::system::stamp();
        self.looked = Instant::now();
        self.all = phai_font::system::installed();
        self.mine.clear();
        let (person, machine) = self.folders.clone();
        for (dir, place) in [(Some(machine), Place::Machine), (person, Place::Mine)] {
            let Some(dir) = dir else { continue };
            for (path, fams) in install::files_in(&dir) {
                for f in fams {
                    self.mine.insert(f.to_lowercase(), place);
                }
                // a family there the machine's list has not (a folder the list does not walk)
                for n in phai_font::system::read_names(&path) {
                    if !self.all.iter().any(|a| a.family.eq_ignore_ascii_case(&n.family)) {
                        self.all.push(n);
                    }
                }
            }
        }
        self.all.sort_by_cached_key(|f| f.family.to_lowercase());
        self.filter_rows();
    }

    /// What the search box has.
    fn search(&self) -> String {
        self.live.edits.get("search").map(|e| e.text.trim().to_lowercase()).unwrap_or_default()
    }

    /// The rows the search and มีภาษาไทย leave, the one chosen kept when it is still there.
    pub fn filter_rows(&mut self) {
        let want = self.search();
        let thai_only = self.live.checked.contains("thai_only");
        let chosen = self.chosen_family();
        let rows: Vec<Row> = self
            .all
            .iter()
            .filter(|f| (!thai_only || f.thai) && (want.is_empty() || f.family.to_lowercase().contains(&want)))
            .map(|f| {
                let mut more = Vec::new();
                if f.thai {
                    more.push("มีภาษาไทย");
                }
                match self.mine.get(&f.family.to_lowercase()) {
                    Some(Place::Mine) => more.push("ติดตั้งโดยคุณ"),
                    Some(Place::Machine) => more.push("ติดตั้งให้ทุกคน"),
                    None => {}
                }
                let more = if more.is_empty() { "ฟอนต์ของระบบ".to_string() } else { more.join(" · ") };
                Row::new(f.family.clone(), f.family.clone()).more(more).font(f.family.clone())
            })
            .collect();
        let thai = self.all.iter().filter(|f| f.thai).count();
        self.live.set_text("count", format!("{} จาก {} ฟอนต์ · {thai} มีภาษาไทย", rows.len(), self.all.len()));
        // the one chosen kept; at the start (nothing chosen yet) the first, so its face shows
        let at = match &chosen {
            Some(c) => rows.iter().position(|r| &r.id == c),
            None if !self.live.lists.contains_key("fonts") && !rows.is_empty() => Some(0),
            None => None,
        };
        let l = self.live.lists.entry("fonts".into()).or_insert_with(List::default);
        l.rows = rows;
        l.chosen = at;
        if at.is_none() {
            l.top = 0;
        }
        self.buttons();
    }

    /// The family chosen in the list.
    pub fn chosen_family(&self) -> Option<String> {
        let l = self.live.lists.get("fonts")?;
        l.chosen.and_then(|i| l.rows.get(i)).map(|r| r.id.clone())
    }

    /// เอาออก only for a family a person installed.
    fn buttons(&mut self) {
        let mine = self.chosen_family().is_some_and(|f| self.mine.contains_key(&f.to_lowercase()));
        if mine {
            self.live.off.remove("remove");
        } else {
            self.live.off.insert("remove".into());
        }
    }

    fn note(&mut self, s: impl Into<String>) {
        self.live.set_text("note", s.into());
    }

    /// What the owner's machine answered about the family asked to be taken out.
    pub fn heard(&mut self, a: OwnerAnswer) {
        let Some((family, _)) = self.taking.clone() else { return };
        match a {
            OwnerAnswer::Yes => self.note(format!("กำลังเอาฟอนต์ {family} ออก…")),
            OwnerAnswer::No => {
                self.taking = None;
                self.owner = None;
                self.note(format!("ยกเลิกแล้ว ยังไม่ได้เอาฟอนต์ {family} ออก"));
            }
            OwnerAnswer::Done(ok) => {
                self.owner = None;
                self.read();
                if !self.taken() && !ok {
                    self.taking = None;
                    self.note(format!("เอาฟอนต์ {family} ออกไม่สำเร็จ"));
                }
            }
        }
    }

    /// The family the owner was asked to take out: gone (said so), or not after a while (said so).
    fn taken(&mut self) -> bool {
        let Some((family, since)) = self.taking.clone() else { return false };
        if self.mine.get(&family.to_lowercase()) != Some(&Place::Machine) {
            self.taking = None;
            self.note(format!("เอาฟอนต์ {family} ออกจากเครื่องแล้ว"));
            return true;
        }
        if since.elapsed() > crate::font::WAIT_ALL {
            self.taking = None;
            self.note(format!("ยังไม่ได้เอาฟอนต์ {family} ออก (ไม่ได้ใส่รหัสผ่าน)"));
            return true;
        }
        false
    }

    /// Family `family` taken out of where it is.
    fn take_out(&mut self, family: &str) {
        match self.mine.get(&family.to_lowercase()).copied() {
            Some(Place::Mine) => {
                let Some(dir) = self.folders.0.clone() else { return };
                match install::remove_family(family, &dir) {
                    Ok(_) => self.note(format!("เอาฟอนต์ {family} ออกแล้ว")),
                    Err(r) => self.note(r.thai(family)),
                }
                self.read();
            }
            Some(Place::Machine) if crate::font::is_root() => {
                match install::remove_family(family, &self.folders.1.clone()) {
                    Ok(_) => self.note(format!("เอาฟอนต์ {family} ออกจากเครื่องแล้ว")),
                    Err(r) => self.note(r.thai(family)),
                }
                self.read();
            }
            Some(Place::Machine) => match phai_ui::drawn::ask_owner_answered(&["unfont", install::MACHINE, family]) {
                Ok(a) => {
                    self.note("รอรหัสผ่านของเจ้าของเครื่อง…");
                    self.taking = Some((family.to_string(), Instant::now()));
                    self.owner = Some(a);
                }
                Err(e) => self.note(format!("ขอสิทธิ์ไม่ได้: {e}")),
            },
            None => self.note(format!("{family} เป็นฟอนต์ที่มากับระบบ เอาออกไม่ได้")),
        }
    }
}

impl FontsEvents for Fonts {
    fn filter(&mut self, _sender: &Control) {
        self.filter_rows();
    }

    fn remove(&mut self, _sender: &Control) {
        let Some(f) = self.chosen_family() else { return };
        if !self.mine.contains_key(&f.to_lowercase()) {
            return;
        }
        let whose = if self.mine.get(&f.to_lowercase()) == Some(&Place::Machine) { "ของทุกคนในเครื่องนี้ (ถามรหัสผ่านของเจ้าของเครื่องก่อน)" } else { "ของคุณ" };
        self.live.dialog = Some(Dialog {
            title: "เอาฟอนต์ออก".into(),
            message: format!("เอาฟอนต์ {f} ออกจากฟอนต์{whose}ไหม เอกสารที่ใช้ฟอนต์นี้จะแสดงด้วยฟอนต์อื่นแทน"),
            buttons: vec![("cancel".into(), "ไม่เอาออก".into()), ("ok".into(), "เอาออก".into())],
            cancel: Some(0),
            ..Dialog::default()
        });
        self.asked = Some(f);
    }
}

impl Program for Fonts {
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

    fn typed(&mut self, id: &str) {
        if id == "search" {
            self.filter_rows();
        }
    }

    fn chose(&mut self, _id: &str, _index: usize) {
        self.buttons();
    }

    fn dialog(&mut self, id: &str, _typed: Option<String>) {
        if let Some(f) = self.asked.take() {
            if id == "ok" {
                self.take_out(&f);
            }
        }
    }

    /// The owner's answers read; the fonts folders looked at once a second: the list read again when
    /// a font came or went.
    fn tick(&mut self) -> bool {
        let got = self.owner.as_mut().map(|a| a.answers()).unwrap_or_default();
        let heard = !got.is_empty();
        for a in got {
            self.heard(a);
        }
        if self.looked.elapsed() < Duration::from_secs(1) {
            return heard;
        }
        self.looked = Instant::now();
        let changed = phai_font::system::stamp() != self.stamp;
        if changed {
            self.read();
        }
        heard | changed | self.taken()
    }

    /// The family chosen in its own face, in the card beside the list.
    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        let Some(card) = FORM.rect(area, "sample") else { return };
        // the words on the card in the person's look (the theme's own were white on a light one)
        let t = phai_surface::look::theme(self.live.theme);
        let (x, room) = (card.x + 20, (card.w - 40) as f32);
        let Some(family) = self.chosen_family() else {
            p.text("เลือกฟอนต์ทางซ้ายเพื่อดูตัวอย่าง", 14.0, x, card.y + 40, t.dim, false);
            return;
        };
        let thai = self.all.iter().find(|f| f.family == family).is_some_and(|f| f.thai);
        let mut y = card.y + 44;
        let name = phai_surface::fit_face(p, &family, &family, 26.0, false, room);
        p.text_face(&family, &name, 26.0, x, y, t.text, false);
        for (size, words) in crate::font::sample_lines(thai) {
            let size = size * 0.8;
            y += (size * 1.7) as i32;
            if y > card.bottom() - 10 {
                break;
            }
            let s = phai_surface::fit_face(p, &family, words, size, false, room);
            p.text_face(&family, &s, size, x, y, t.dim, false);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A family of the machine's the owner was asked to take out: the line says when it is gone,
    /// and says it was not when no password came after a while.
    #[test]
    fn the_owner_s_removal_is_followed() {
        let k = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai/kanit/Kanit-Bold.ttf");
        let Ok((data, c)) = install::read_checked(&k) else { return eprintln!("skipped: no Kanit here") };
        let machine = std::env::temp_dir().join(format!("phai-font-manager-machine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&machine);
        let file = install::install(&data, &c, &machine, &[]).unwrap();
        let mut l = Fonts::with_folders(None, machine.clone());
        assert_eq!(l.mine.get("kanit"), Some(&Place::Machine));
        // asked, the password not typed yet: nothing said
        l.taking = Some(("Kanit".into(), Instant::now()));
        assert!(!l.taken());
        // the owner's phai-font-manager took it out: the list read again, the line says so
        std::fs::remove_file(&file).unwrap();
        l.read();
        assert!(l.taken());
        assert_eq!(l.live.text["note"], "เอาฟอนต์ Kanit ออกจากเครื่องแล้ว");
        assert!(l.taking.is_none() && !l.taken(), "said once");
        // asked again and no password for longer than the wait: said it was not taken out
        install::install(&data, &c, &machine, &[]).unwrap();
        l.read();
        let long_ago = Instant::now().checked_sub(crate::font::WAIT_ALL + Duration::from_secs(1));
        if let Some(t) = long_ago {
            l.taking = Some(("Kanit".into(), t));
            assert!(l.taken());
            assert!(l.live.text["note"].starts_with("ยังไม่ได้เอาฟอนต์ Kanit ออก"));
        }
        // the owner cancels: said at once, nothing waited for
        l.taking = Some(("Kanit".into(), Instant::now()));
        l.heard(OwnerAnswer::Yes);
        assert_eq!(l.live.text["note"], "กำลังเอาฟอนต์ Kanit ออก…");
        l.heard(OwnerAnswer::No);
        assert_eq!(l.live.text["note"], "ยกเลิกแล้ว ยังไม่ได้เอาฟอนต์ Kanit ออก");
        assert!(l.taking.is_none());
        // it ran and failed (the family still there): said so
        l.taking = Some(("Kanit".into(), Instant::now()));
        l.heard(OwnerAnswer::Done(false));
        assert_eq!(l.live.text["note"], "เอาฟอนต์ Kanit ออกไม่สำเร็จ");
        // it ran and the family is gone: said it is out
        let file = install::files_in(&machine).into_iter().next().unwrap().0;
        std::fs::remove_file(file).unwrap();
        l.taking = Some(("Kanit".into(), Instant::now()));
        l.heard(OwnerAnswer::Done(true));
        assert_eq!(l.live.text["note"], "เอาฟอนต์ Kanit ออกจากเครื่องแล้ว");
        let _ = std::fs::remove_dir_all(&machine);
    }
}
