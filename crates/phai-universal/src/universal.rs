//! The window of ป่าไผ่ (universal.phf): programs of other families looked for, installed, opened, brought up to date, taken off.
//! It only shows what the engine says (`work`), and asks it for what the person presses.

use crate::universal_ui::{clicked, UniversalEvents, FORM, OWN_SIZE};
use crate::work::{same, Ask, Told, Worker};
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::{Key, OwnerAnswer, OwnerAsked, Program};
use phai_universal::catalogue::{self, App, KINDS};
use phai_universal::family::{self, Family, ALL};
use phai_universal::programs::{self, Plan, What};
use phai_universal::{lists, size, tried, Home, Trouble, Work};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The most rows a search shows: past these a person types another word.
const ROWS: usize = 200;
/// Pictures read in one round, so that typing never waits for them.
const PICTURES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Find,
    Here,
    Updates,
}

type Picture = Option<(usize, usize, Vec<u8>)>;

pub struct Universal {
    live: Live,
    home: Home,
    family: &'static Family,
    worker: Option<Worker>,
    page: Page,
    apps: Vec<App>,
    when: Option<u64>,
    here: Vec<programs::Program>,
    newer: Option<Vec<(programs::Program, Plan)>>,
    /// What the card is about.
    chosen: Option<What>,
    plan: Option<Result<Box<Plan>, Trouble>>,
    /// The person's word on the network for a program not installed yet; None: as its kind suggests.
    network: Option<bool>,
    /// What is going on, and whether it may be stopped.
    work: Option<Work>,
    waits: usize,
    /// What was last done, or why not.
    said: String,
    pictures: HashMap<String, Picture>,
    asked: Option<(OwnerAsked, String)>,
}

/// Where an installed program came from.
fn whose(p: &programs::Program) -> &'static str {
    if p.own { "ไฟล์ของคุณเอง" } else { family::of(&p.family).map_or("ค่ายอื่น", |f| f.name) }
}

/// A version as its makers number it: without the family's own additions.
fn plainly(v: &str) -> &str {
    let v = v.split_once(':').map_or(v, |x| x.1);
    let v = v.rsplit_once('-').map_or(v, |x| x.0);
    v.split(['+', '~']).next().filter(|x| !x.is_empty()).unwrap_or(v)
}

/// `20261230093000` as "30 ธ.ค. 2569"; None: no such day.
fn day(when: u64) -> Option<String> {
    const MONTHS: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];
    let d = when / 1_000_000;
    let m = MONTHS.get((d / 100 % 100).checked_sub(1)? as usize)?;
    Some(format!("{} {m} {}", d % 100, d / 10_000 + 543))
}

fn picture(p: &Path) -> Picture {
    let limits = phai_image::Limits::default();
    let i = phai_image::decode_with(&std::fs::read(p).ok()?, &limits).ok()?;
    Some((i.width, i.height, i.rgba))
}

impl Universal {
    /// `works`: with its worker; without one it is a picture of what is there.
    pub fn new(home: Home, family: &'static Family, works: bool, file: Option<PathBuf>) -> Universal {
        let mut live = FORM.live();
        let mut kinds = phai_surface::Combo::new(std::iter::once("ทุกหมวด").chain(KINDS.iter().map(|k| k.0)).map(String::from).collect());
        kinds.chosen = Some(0);
        live.combos.insert("kind".into(), kinds);
        let mut families = phai_surface::Combo::new(ALL.iter().map(|f| f.name.to_string()).collect());
        families.chosen = ALL.iter().position(|f| f.id == family.id);
        live.combos.insert("family".into(), families);
        let worker = works.then(|| Worker::new(home.clone(), family));
        let mut u = Universal { live, home, family, worker, page: Page::Find, apps: vec![], when: None, here: vec![], newer: None, chosen: None, plan: None, network: None, work: None, waits: 0, said: String::new(), pictures: HashMap::new(), asked: None };
        u.show(Page::Find);
        if let Some(f) = file {
            u.choose(What::File(f));
        }
        if u.worker.is_some() {
            // the first time there is no list: it is brought at once, that being all there is to do
            u.ask(if lists::when(&u.home, family).is_some() { Ask::Apps } else { Ask::Turn(family) });
        }
        u
    }

    /// The same without a worker: what is on the disk read here (the pictures for docs and drafts).
    pub fn still(&mut self) {
        self.told(lists::apps(&self.home, self.family).map_or_else(Told::Failed, |a| Told::Apps(a, lists::when(&self.home, self.family))));
        while self.more_pictures() {}
    }

    /// For a picture: a program chosen, worked out here.
    pub fn look_at(&mut self, name: &str) {
        let w = What::Named(name.into());
        self.choose(w.clone());
        let p = lists::index(&self.home, self.family).and_then(|i| programs::plan(&self.home, &i, &w)).map(Box::new);
        self.told(Told::Plan(w, p));
        let row = |l: &List| l.rows.iter().position(|r| r.id == name);
        for id in ["found", "mine"] {
            if let Some(l) = self.live.lists.get_mut(id) {
                l.chosen = row(l);
            }
        }
    }

    pub fn search(&mut self, words: &str) {
        self.live.edits.entry("words".into()).or_default().text = words.into();
        self.fill();
        while self.more_pictures() {}
    }

    fn ask(&mut self, a: Ask) {
        let Some(w) = &self.worker else { return };
        if !matches!(a, Ask::Plan(_)) {
            self.waits += 1;
        }
        if matches!(a, Ask::Refresh | Ask::Turn(_) | Ask::Install(..) | Ask::Remove(_) | Ask::UpdateAll) {
            self.work = Some(Work::Choosing);
            self.said.clear();
        }
        w.ask(a);
    }

    pub fn show(&mut self, page: Page) {
        self.page = page;
        self.here = programs::installed(&self.home);
        self.chosen = None;
        self.plan = None;
        self.live.check_nav(&FORM, ["find", "here", "updates"][page as usize]);
        self.live.set_text("title", if page == Page::Here { "โปรแกรมที่ติดตั้งแล้ว" } else { "อัปเดตโปรแกรม" });
        if page == Page::Updates && self.work.is_none() && self.when.is_some() {
            self.newer = None;
            self.ask(Ask::Newer);
        }
        self.fill();
    }

    fn installed(&self, name: &str) -> Option<&programs::Program> {
        self.here.iter().find(|p| p.name == name)
    }

    fn app(&self, name: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.package == name)
    }

    /// The name of what is chosen, once it is known.
    fn chosen_name(&self) -> Option<String> {
        match self.chosen.as_ref()? {
            What::Named(n) => Some(n.clone()),
            What::File(_) => self.plan.as_ref()?.as_ref().ok().map(|p| p.name.clone()),
        }
    }

    fn row(&self, id: &str, words: &str, more: &str, icon: &str) -> Row {
        let row = Row::new(id, words).more(more);
        match self.pictures.get(icon) {
            Some(Some((w, h, px))) => row.picture(*w, *h, px.clone()),
            _ => row.icon("window"),
        }
    }

    fn row_here(&self, p: &programs::Program) -> Row {
        let from = whose(p);
        let more = format!("{from} · รุ่น {} · {}", plainly(&p.version), size(p.size));
        self.row(&p.name, p.title(), &more, &format!("here:{}", p.name))
    }

    /// The lists, as the page and the words are.
    fn fill(&mut self) {
        let (id, rows) = match self.page {
            Page::Find => {
                let words = self.live.edits.get("words").map(|e| e.text.clone()).unwrap_or_default();
                let kind = self.live.combos.get("kind").and_then(|c| c.chosen).and_then(|k| k.checked_sub(1));
                let first = words.trim().is_empty() && kind.is_none();
                let found = if first { catalogue::picks(&self.apps) } else { catalogue::find(&self.apps, &words, kind) };
                let row = |i: usize| {
                    let a = &self.apps[i];
                    let r = self.row(&a.package, &a.shown(), a.says(), &a.icon);
                    if self.installed(&a.package).is_some() { r.cells(["ติดตั้งแล้ว"]) } else { r }
                };
                let mut rows: Vec<Row> = found.into_iter().take(ROWS).map(row).collect();
                if first && !rows.is_empty() {
                    rows.insert(0, Row::heading("โปรแกรมที่คนใช้บ่อย"));
                }
                ("found", rows)
            }
            Page::Here => ("mine", self.here.iter().map(|p| self.row_here(p)).collect()),
            Page::Updates => {
                let list = self.newer.iter().flatten();
                ("new", list.map(|(p, n)| self.row(&p.name, p.title(), &(if p.version == n.version { "ส่วนที่โปรแกรมนี้ใช้มีรุ่นใหม่".into() } else { if plainly(&p.version) == plainly(&n.version) { format!("รุ่น {} แก้ไขแล้ว", plainly(&n.version)) } else { format!("{} เป็น {}", plainly(&p.version), plainly(&n.version)) } } + &format!(" · โหลด {}", size(n.bring))), &format!("here:{}", p.name))).collect())
            }
        };
        let old = self.live.lists.get(id);
        let mut l = List { rows, ..List::default() };
        if let Some(What::Named(n)) = &self.chosen {
            l.chosen = l.rows.iter().position(|r| r.id == *n);
        }
        if let Some(o) = old.filter(|o| o.rows.len() == l.rows.len() && o.rows.iter().zip(&l.rows).all(|(a, b)| a.id == b.id)) {
            l.top = o.top;
        }
        self.live.lists.insert(id.into(), l);
        // the words of an empty list: not that all is newest before that is known
        self.live.set_text("new", if self.newer.is_some() { "ทุกโปรแกรมเป็นรุ่นล่าสุดแล้ว" } else { "" });
        self.card();
    }

    /// Reads the pictures of the rows shown, some at a time; false when there are none left to read.
    fn more_pictures(&mut self) -> bool {
        let want: Vec<(String, Option<PathBuf>)> = match self.page {
            Page::Find => {
                let rows = self.live.lists.get("found").map_or(&[][..], |l| &l.rows);
                let names = rows.iter().filter_map(|r| self.app(&r.id)).map(|a| a.icon.clone()).filter(|n| !n.is_empty() && !self.pictures.contains_key(n));
                names.take(PICTURES).map(|n| (n.clone(), lists::icon(&self.home, self.family, &n))).collect()
            }
            _ => {
                let names = self.here.iter().map(|p| (format!("here:{}", p.name), p.name.clone())).filter(|n| !self.pictures.contains_key(&n.0));
                names.take(PICTURES).map(|(k, n)| (k, Some(self.home.icons().join(format!("{n}.0.png"))))).collect()
            }
        };
        if want.is_empty() {
            return false;
        }
        for (n, at) in want {
            let p = at.and_then(|p| picture(&p));
            self.pictures.insert(n, p);
        }
        self.fill();
        true
    }

    fn choose(&mut self, w: What) {
        self.plan = None;
        self.network = None;
        self.said.clear();
        let known = matches!(&w, What::Named(n) if self.installed(n).is_some());
        self.chosen = Some(w.clone());
        if !known {
            self.ask(Ask::Plan(w));
        }
        self.card();
    }

    /// What is under the list: the program chosen, what it takes, and what may be done with it.
    fn card(&mut self) {
        let name = self.chosen_name();
        let here = name.as_deref().and_then(|n| self.installed(n)).cloned();
        let app = name.as_deref().and_then(|n| self.app(n)).cloned();
        let busy = self.work.is_some();
        let updates = self.page == Page::Updates;
        let (title, mut about);
        let mut facts = String::new();
        let mut may = false;
        if updates {
            let n = self.newer.as_ref().map(Vec::len);
            title = match n {
                None if self.when.is_none() => "ยังไม่มีรายชื่อโปรแกรม".into(),
                None => "กำลังดูว่ามีรุ่นใหม่หรือไม่".into(),
                Some(0) => "ไม่มีอะไรต้องอัปเดต".into(),
                Some(n) => format!("มีรุ่นใหม่ {n} โปรแกรม"),
            };
            facts = n.filter(|n| *n > 0).map(|_| format!("ต้องโหลดทั้งหมด {}", size(self.newer.iter().flatten().map(|x| x.1.bring).sum()))).unwrap_or_default();
            about = "กด “โหลดรายชื่อใหม่” เพื่อดูรุ่นล่าสุดจากผู้ทำ".into();
        } else if let Some(w) = &self.chosen {
            title = match (&here, &app, w) {
                (Some(p), None, _) => p.title().into(),
                (Some(p), _, _) if self.page == Page::Here => p.title().into(),
                (_, Some(a), _) => a.shown(),
                (None, None, What::Named(n)) => n.clone(),
                (None, None, What::File(f)) => name.clone().unwrap_or_else(|| f.file_name().unwrap_or_default().to_string_lossy().into_owned()),
            };
            about = app.as_ref().map(|a| a.says().to_owned()).unwrap_or_default();
            match (&here, &self.plan) {
                (Some(p), _) => {
                    let from = whose(p);
                    facts = format!("{from} · รุ่น {} · ใช้พื้นที่ {}", plainly(&p.version), size(p.size));
                }
                (None, None) => facts = "กำลังดูว่าต้องใช้อะไรบ้าง".into(),
                (None, Some(Err(e))) => facts = e.thai(),
                (None, Some(Ok(p))) => {
                    may = true;
                    let licence = app.as_ref().map(|a| a.licence.as_str()).filter(|l| !l.is_empty() && l.chars().count() <= 24).map(|l| format!(" · {l}")).unwrap_or_default();
                    facts = format!("{} · รุ่น {} · โหลด {} ใช้พื้นที่ {}{licence}", if p.own.is_some() { "ไฟล์ของคุณเอง" } else { self.family.name }, plainly(&p.version), size(p.bring), size(p.size));
                    if p.own.is_some() {
                        about = format!("ไฟล์นี้ไม่มีลายเซ็นของค่ายใดรับรอง ติดตั้งเมื่อรู้ว่ามาจากใคร{}{}", if p.about.is_empty() { "" } else { " · " }, p.about);
                    }
                }
            }
            if let Some(t) = name.as_deref().and_then(|n| tried::of(here.as_ref().map_or(self.family.id, |p| &p.family[..]), n)) {
                about = format!("{about}{}{}", if about.is_empty() { "" } else { " · " }, t.thai());
            }
        } else if self.page == Page::Find && self.apps.is_empty() {
            title = if busy { "กำลังเตรียมรายชื่อโปรแกรม" } else { "ยังไม่มีรายชื่อโปรแกรม" }.into();
            about = "รายชื่อมาจากคลังของค่ายนั้นเอง ตรวจลายเซ็นทุกครั้งก่อนใช้".into();
        } else {
            title = "เลือกโปรแกรมจากรายการ".into();
            // its motto (the owner, 2026-12-31)
            facts = "โปรแกรมจากทุกค่าย อยู่ในป่าเดียวกัน".into();
            about = "โปรแกรมอยู่ในห้องของตัวเอง เห็นเฉพาะโฟลเดอร์งานของคุณ ถอนแล้วไม่เหลืออะไรค้าง".into();
        }
        if !self.said.is_empty() {
            facts = self.said.clone();
        }
        self.live.set_text("name", title);
        self.live.set_text("facts", facts);
        self.live.set_text("about", about);
        // a program of the internet is of no use without it: ticked, and there to be unticked
        let online = here.as_ref().map(|p| p.network).or(self.network).unwrap_or_else(|| app.as_ref().is_some_and(|a| a.kinds.iter().any(|k| k == "Network")));
        if online {
            self.live.checked.insert("network".into());
        } else {
            self.live.checked.remove("network");
        }
        let when = match self.when.and_then(day) {
            Some(d) => format!("รายชื่อวันที่ {d}"),
            None => String::new(),
        };
        self.live.set_text("when", when);
        if let Some(w) = &self.work {
            self.live.set_text("doing", w.thai());
            self.live.value.insert("bar".into(), w.part() as f32 / 1000.0);
        }
        let stops = matches!(self.work, Some(Work::List(..) | Work::Bringing(..)));
        let has = here.is_some();
        for (id, on) in [
            ("words", self.page == Page::Find),
            ("kind", self.page == Page::Find),
            ("title", self.page != Page::Find),
            ("found", self.page == Page::Find),
            ("mine", self.page == Page::Here),
            ("new", updates),
            ("network", !updates && !busy && (has || may)),
            ("open", !updates && !busy && has),
            ("remove", !updates && !busy && has),
            ("install", !updates && !busy && !has && may),
            ("update_all", updates && !busy && self.newer.as_ref().is_some_and(|n| !n.is_empty())),
            ("refresh", !busy),
            ("doing", busy),
            ("bar", busy),
            ("stop", stops),
        ] {
            if on {
                self.live.hidden.remove(id);
            } else {
                self.live.hidden.insert(id.into());
            }
        }
    }

    pub fn told(&mut self, t: Told) {
        if !matches!(t, Told::Now(_) | Told::Plan(..)) {
            self.waits = self.waits.saturating_sub(1);
            if self.waits == 0 {
                self.work = None;
            }
        }
        match t {
            Told::Now(w) => self.work = Some(w),
            Told::Apps(a, when) => {
                (self.apps, self.when) = (a, when);
                if self.page == Page::Updates {
                    self.newer = None;
                    self.ask(Ask::Newer);
                }
            }
            Told::Plan(w, p) => {
                if self.chosen.as_ref().is_some_and(|c| same(c, &w)) {
                    self.plan = Some(p);
                }
            }
            Told::Newer(n) => self.newer = Some(n),
            Told::Done(s) => {
                self.said = s;
                self.here = programs::installed(&self.home);
                self.pictures.retain(|k, _| !k.starts_with("here:"));
                if self.page == Page::Updates {
                    self.ask(Ask::Newer);
                } else if let Some(w) = self.chosen.clone().filter(|w| matches!(w, What::Named(n) if self.installed(n).is_none())) {
                    // taken off: it may be installed again
                    if self.page == Page::Find {
                        self.plan = None;
                        self.ask(Ask::Plan(w));
                    } else {
                        self.chosen = None;
                    }
                }
            }
            Told::Failed(e) => {
                self.said = e.thai();
                self.here = programs::installed(&self.home);
            }
        }
        self.fill();
    }

    fn open_chosen(&mut self) {
        let Some(p) = self.chosen_name().and_then(|n| self.installed(&n).cloned()) else { return };
        let title = p.title().to_owned();
        match phai_ui::drawn::ask_owner_answered(&["open", &format!("app phai-universal.{}.0", p.name)]) {
            Ok(a) => {
                self.said = format!("กำลังเปิด {title}");
                self.asked = Some((a, title));
            }
            Err(_) => self.said = "เปิดจากตรงนี้ไม่ได้ ลองเปิดจากเมนูไผ่".into(),
        }
        self.card();
    }
}

impl UniversalEvents for Universal {
    fn page(&mut self, c: &Control) {
        self.said.clear();
        self.show(match c.id {
            "here" => Page::Here,
            "updates" => Page::Updates,
            _ => Page::Find,
        });
    }

    fn refresh(&mut self, _: &Control) {
        self.ask(Ask::Refresh);
        self.card();
    }

    fn kind(&mut self, _: &Control) {
        self.fill();
    }

    /// Another family: what was shown of the one before goes at once.
    fn family(&mut self, _: &Control) {
        let i = self.live.combos.get("family").and_then(|c| c.chosen);
        let Some(f) = i.and_then(|i| ALL.get(i).copied()).filter(|f| f.id != self.family.id) else { return };
        if self.work.is_some() {
            // what is going on is of the family before: it stays until that has ended
            if let Some(c) = self.live.combos.get_mut("family") {
                c.chosen = ALL.iter().position(|f| f.id == self.family.id);
            }
            return;
        }
        self.family = f;
        (self.apps, self.when) = (vec![], None);
        self.pictures.retain(|k, _| k.starts_with("here:"));
        if self.page == Page::Find {
            self.chosen = None;
            self.plan = None;
        }
        self.ask(Ask::Turn(f));
        self.fill();
    }

    fn network(&mut self, _: &Control) {
        let on = self.live.checked.contains("network");
        match self.chosen_name().filter(|n| self.installed(n).is_some()) {
            Some(n) => self.ask(Ask::Network(n, on)),
            None => self.network = Some(on),
        }
        self.card();
    }

    fn open(&mut self, _: &Control) {
        self.open_chosen();
    }

    fn remove(&mut self, _: &Control) {
        let Some(p) = self.chosen_name().and_then(|n| self.installed(&n).cloned()) else { return };
        if programs::is_open(std::path::Path::new("/proc"), &p.name) {
            self.said = Trouble::Open(p.title().into()).thai();
            return self.card();
        }
        let words = format!("{} และการตั้งค่าของมันจะถูกลบ ({}) เอกสารที่คุณทำไว้ยังอยู่ครบ", p.title(), size(p.size));
        self.live.dialog = Some(phai_surface::Dialog::confirm("ถอนโปรแกรมออก", &words, "ยกเลิก", "ถอนออก"));
    }

    fn install(&mut self, _: &Control) {
        let on = self.live.checked.contains("network");
        let app = self.chosen_name().and_then(|n| self.app(&n).cloned());
        if let Some(Ok(p)) = self.plan.as_ref().filter(|_| self.work.is_none()) {
            let p = p.clone();
            // from here it is known by its name
            self.chosen = Some(What::Named(p.name.clone()));
            self.ask(Ask::Install(p, app, on));
        }
        self.card();
    }

    fn update_all(&mut self, _: &Control) {
        self.ask(Ask::UpdateAll);
        self.card();
    }

    fn stop(&mut self, _: &Control) {
        if let Some(w) = &self.worker {
            w.stop();
        }
    }
}

impl Program for Universal {
    fn form(&self) -> &Form<'static> {
        &FORM
    }
    fn live(&self) -> &Live {
        &self.live
    }
    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }
    fn own_size(&self) -> bool {
        OWN_SIZE
    }
    fn busy(&self) -> bool {
        self.work.is_some()
    }
    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }
    fn typed(&mut self, id: &str) {
        if id == "words" {
            self.chosen = None;
            self.fill();
        }
    }
    fn chose(&mut self, id: &str, i: usize) {
        if let Some(n) = self.live.lists.get(id).filter(|_| id != "new").and_then(|l| l.rows.get(i)).filter(|r| !r.heading).map(|r| r.id.clone()) {
            self.choose(What::Named(n));
        }
    }
    fn open_row(&mut self, id: &str, _: usize) {
        if id != "new" {
            self.open_chosen();
        }
    }
    fn key(&mut self, k: Key) {
        if k == Key::Delete && self.page == Page::Here && self.work.is_none() {
            if let Some(c) = FORM.get("remove") {
                UniversalEvents::remove(self, c);
            }
        }
    }
    fn dialog(&mut self, id: &str, _: Option<String>) {
        if let Some(n) = self.chosen_name().filter(|_| id == "ok") {
            self.ask(Ask::Remove(n));
            self.card();
        }
    }
    fn tick(&mut self) -> bool {
        let mut new = vec![];
        if let Some(w) = &self.worker {
            new.extend(w.told.try_iter());
        }
        let mut changed = !new.is_empty();
        for t in new {
            self.told(t);
        }
        if let Some((a, title)) = &mut self.asked {
            let said = match a.answers().last() {
                Some(OwnerAnswer::No) => Some(format!("เปิด {title} ไม่ได้")),
                Some(_) => Some(String::new()),
                None if a.ended() => Some(String::new()),
                None => None,
            };
            if let Some(s) = said {
                (self.said, self.asked) = (s, None);
                self.card();
                changed = true;
            }
        }
        self.more_pictures() || changed
    }
    /// What is being brought stops, what came kept; what is being laid down ends or is swept the next time.
    fn closing(&mut self) {
        if let Some(w) = &self.worker {
            w.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_universal::family::DEBIAN;

    fn app(package: &str, name: &str, kind: &str) -> App {
        App { id: package.into(), package: package.into(), name: name.into(), kinds: vec![kind.into()], ..App::default() }
    }

    #[test]
    fn found_chosen_and_worked_out() {
        let home = std::env::temp_dir().join(format!("phai-universal-window-{}", std::process::id()));
        let mut u = Universal::new(Home::at(&home), &DEBIAN, false, None);
        assert!(u.live.hidden.contains("install") && u.live.text["name"].contains("ยังไม่มีรายชื่อ"));
        u.told(Told::Apps(vec![app("gimp", "GIMP", "Graphics"), app("firefox-esr", "Firefox", "Network"), app("zz", "ZZ", "Game")], Some(20_261_230_093_000)));
        let rows = |u: &Universal| u.live.lists["found"].rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(rows(&u).len(), 3, "a heading and the two people mean");
        assert!(u.live.text["when"].ends_with("30 ธ.ค. 2569"));
        u.search("zz");
        assert_eq!(rows(&u), ["zz"]);
        u.search("");
        // the heading is no program
        u.chose("found", 0);
        assert!(u.chosen.is_none());
        for (n, on) in [("firefox-esr", true), ("gimp", false)] {
            u.chose("found", rows(&u).iter().position(|r| r == n).unwrap());
            assert!(u.live.hidden.contains("install"), "nothing to press before its size is known");
            let plan = Plan { name: n.into(), version: "1".into(), about: String::new(), packages: vec![], own: None, bring: 5 << 20, lay: 0, size: 9 << 20 };
            // one passed over says nothing here
            u.told(Told::Plan(What::Named("other".into()), Ok(Box::new(plan.clone()))));
            assert!(u.live.hidden.contains("install"));
            u.told(Told::Plan(What::Named(n.into()), Ok(Box::new(plan))));
            assert!(!u.live.hidden.contains("install") && u.live.text["facts"].contains("5.0 MB"), "{}", u.live.text["facts"]);
            assert_eq!(u.live.checked.contains("network"), on, "{n}");
        }
        u.told(Told::Plan(What::Named("gimp".into()), Err(Trouble::Room(9 << 30, 1 << 30))));
        assert!(u.live.hidden.contains("install") && u.live.text["facts"].contains("พื้นที่ไม่พอ"));
    }

    #[test]
    fn days() {
        assert_eq!(["3.0.4-3+deb13u11", "1:2.45~rc1-2", "10", "1.2+dfsg-1"].map(plainly), ["3.0.4", "2.45", "10", "1.2"]);
        assert_eq!((day(20_260_101_000_000).as_deref(), day(0), day(20_261_301_000_000)), (Some("1 ม.ค. 2569"), None, None));
    }
}
