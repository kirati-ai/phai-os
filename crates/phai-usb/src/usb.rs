//! Usb: Phai's install stick made with one button. Phai Studio made this file once; it is yours. The form itself is in
//! usb_ui.rs, which Phai Studio writes from usb.phf.
//!
//! One stick in the machine is chosen by itself; of several the person chooses, never the program. The stick asked about in
//! the question is the one written: [`crate::job::Job`] holds who it is, and phai-stick asks it again.

use crate::find::{self, Found, News};
use crate::job::{self, Job, Stop, Told};
use crate::language::{english, say, set_english};
use crate::usb_ui::{clicked, UsbEvents, FORM};
use phai_stick::{refuse, same, sticks, Disk, Step};
use phai_surface::{Control, Dialog, Form, Live};
use phai_ui::drawn::{Order, Program};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

pub enum At {
    Choosing,
    /// Windows asks the person for the administrator, or the second run is on its way.
    Asking,
    Working { step: Step, at: u64, len: u64, since: Instant },
    Stopping,
    Done { gone: bool },
    Failed(String),
}

pub struct Usb {
    live: Live,
    pub at: At,
    images: Vec<Found>,
    /// A file the person chose themselves, kept whatever the folders hold.
    own: Option<Found>,
    image: Option<PathBuf>,
    disks: Option<Vec<Disk>>,
    stick: Option<Disk>,
    /// What the question on the screen is about.
    asked: Option<Job>,
    /// The stick being made, or made last.
    making: Option<Disk>,
    news: Option<Receiver<News>>,
    told: Option<Receiver<Told>>,
    stop: Stop,
    window: isize,
    order: Option<Order>,
}

/// Words Studio writes in both languages, `ไทย · English`: whole in Thai, the English alone in English.
fn one_language(both: &'static str) -> &'static str {
    if english() { both.rsplit(" · ").next().unwrap_or(both) } else { both }
}

/// SanDisk 3.2Gen1 · 62 GB · ไดรฟ์ E:
pub fn stick_words(d: &Disk) -> String {
    let name = d.name.strip_prefix("USB ").unwrap_or(&d.name).trim();
    let unnamed = say("USB ไม่มีชื่อ");
    let mut s = format!("{} · {}", if name.is_empty() { &unnamed } else { name }, job::size(d.bytes));
    if !d.volumes.is_empty() {
        let v: Vec<&str> = d.volumes.iter().map(|v| v.trim_end_matches('\\')).collect();
        s += &format!(" · {} {}", say("ไดรฟ์"), v.join(" "));
    }
    s
}

impl Usb {
    /// `watching`: what is there is looked for; without it (a picture, a test) it is given.
    pub fn new(watching: bool) -> Usb {
        let mut u = Usb {
            live: Live { css: crate::usb_ui::sheet(), ..Live::default() },
            at: At::Choosing,
            images: vec![],
            own: None,
            image: None,
            disks: None,
            stick: None,
            asked: None,
            making: None,
            news: watching.then(find::watch),
            told: None,
            stop: Stop::default(),
            window: 0,
            order: None,
        };
        u.speak();
        u
    }

    /// Every word in the language now: the form's own from its table, the rest by [`say`] as they are shown.
    fn speak(&mut self) {
        crate::usb_ui::set_language(&mut self.live, if english() { "en" } else { "" });
        self.show();
    }

    fn all_images(&self) -> Vec<&Found> {
        self.own.iter().chain(self.images.iter().filter(|f| self.own.as_ref().is_none_or(|o| o.path != f.path))).collect()
    }

    fn chosen_image(&self) -> Option<&Found> {
        self.all_images().into_iter().find(|f| Some(&f.path) == self.image.as_ref())
    }

    fn sticks(&self) -> Vec<Disk> {
        sticks(self.disks.clone().unwrap_or_default())
    }

    pub fn hear(&mut self, n: News) {
        match n {
            News::Images(i) => self.images = i,
            News::Disks(d) => self.disks = Some(d),
            News::NoDisks => self.disks = Some(vec![]),
        }
        if self.chosen_image().is_none() {
            self.image = self.all_images().first().map(|f| f.path.clone());
        }
        let sticks = self.sticks();
        let kept = self.stick.as_ref().and_then(|c| sticks.iter().find(|d| same(c, d)));
        self.stick = kept.or(if sticks.len() == 1 { sticks.first() } else { None }).cloned();
        // A question about a stick that is gone is no question.
        if self.asked.as_ref().is_some_and(|j| !sticks.iter().any(|d| same(&j.disk, d))) {
            self.asked = None;
            self.live.dialog = None;
        }
        self.show();
    }

    pub fn told(&mut self, t: Told) {
        self.at = match t {
            // A step already on its way when stop was pressed.
            Told::Step(..) if matches!(self.at, At::Stopping) => At::Stopping,
            Told::Step(step, at, len) => {
                let since = match self.at { At::Working { step: s, since, .. } if s == step => since, _ => Instant::now() };
                At::Working { step, at, len, since }
            }
            Told::Done(gone) => At::Done { gone },
            Told::Stopped => At::Failed("หยุดแล้ว USB นี้ยังใช้ติดตั้งไม่ได้ กด ลองใหม่ เพื่อทำให้เสร็จ".into()),
            Told::SaidNo => At::Choosing,
            Told::Failed(why) => At::Failed(why),
        };
        if !matches!(self.at, At::Working { .. } | At::Stopping) {
            self.told = None;
        }
        self.show();
    }

    /// Why a USB disk that is in the machine is not offered, or how to go on.
    fn hint(&self) -> String {
        let Some(disks) = &self.disks else { return "กำลังหา USB…".into() };
        let sticks = self.sticks();
        if let (Some(s), Some(i)) = (&self.stick, self.chosen_image()) {
            if s.bytes < i.bytes {
                return job::thai(&phai_stick::Error::TooSmall { image: i.bytes, disk: s.bytes });
            }
        }
        if !sticks.is_empty() {
            return if self.stick.is_some() { "ข้อมูลใน USB นี้จะถูกลบทั้งหมด".into() } else { "มี USB หลายอัน เลือกอันที่ลบได้".into() };
        }
        match disks.iter().find(|d| d.usb && !d.system) {
            Some(d) if d.removable && d.bytes == 0 => "มี USB เสียบอยู่แต่ยังใช้ไม่ได้ ถอดแล้วเสียบใหม่อีกครั้ง".into(),
            Some(d) if d.removable && d.read_only => "USB นี้ล็อกไม่ให้เขียน เลื่อนสวิตช์ที่ตัว USB ก่อน".into(),
            Some(d) => format!("{} ไม่ใช่ USB แบบแท่ง จึงไม่ให้เลือก กันลบผิดตัว", stick_words(d)),
            None => "เสียบ USB ขนาด 4 GB ขึ้นไป แล้วจะขึ้นตรงนี้เอง".into(),
        }
    }

    fn show(&mut self) {
        let images: Vec<String> = self.all_images().iter().map(|f| f.words()).collect();
        let image = self.all_images().iter().position(|f| Some(&f.path) == self.image.as_ref());
        let sticks = self.sticks();
        let stick = self.stick.as_ref().and_then(|c| sticks.iter().position(|d| same(c, d)));
        let choosing = matches!(self.at, At::Choosing | At::Failed(_));
        let mut set = |id: &str, items: Vec<String>, chosen, none: &str| {
            let empty = items.is_empty();
            let c = self.live.combos.entry(id.into()).or_default();
            c.items = if empty { vec![say(none)] } else { items };
            c.chosen = if empty { Some(0) } else { chosen };
            c.words = Some(say("เลือกหนึ่งอัน"));
            // A list held open is let go when what it holds is no more.
            if empty || !choosing {
                c.open = false;
                self.live.off.insert(id.into());
            } else {
                self.live.off.remove(id);
            }
        };
        set("image", images, image, "ยังไม่มีไฟล์ กด เลือกไฟล์");
        // After the work the stick is gone from the list; what was made stays written there.
        let sticks_shown: Vec<String> = match (&self.making, choosing) {
            (Some(d), false) => vec![stick_words(d)],
            _ => sticks.iter().map(stick_words).collect(),
        };
        set("stick", sticks_shown, if choosing { stick } else { Some(0) }, "ยังไม่ได้เสียบ USB");

        let ready = self.chosen_image().zip(self.stick.as_ref()).is_some_and(|(i, s)| s.bytes >= i.bytes && refuse(s).is_none());
        let hint = self.hint();
        let (mut status, mut note, mut bar) = (String::new(), String::new(), None);
        match &self.at {
            At::Choosing => {
                if self.chosen_image().is_none() {
                    note = "โหลดไฟล์ .iso จาก phai-os.monrak.net ก่อน แล้วจะขึ้นมาให้เอง".into();
                }
            }
            At::Asking => {
                status = "รอสิทธิ์ผู้ดูแลเครื่อง".into();
                note = "Windows กำลังถาม กด ใช่ เพื่อให้เขียน USB ได้".into();
                bar = Some(0.0);
            }
            At::Working { step, at, len, since } => {
                let part = *at as f32 / (*len).max(1) as f32;
                let (words, from) = match step {
                    Step::Checking => ("กำลังตรวจไฟล์", 0.0),
                    Step::Writing => ("กำลังเขียน", 0.0),
                    Step::ReadingBack => ("กำลังอ่านกลับมาตรวจ", 0.5),
                };
                status = format!("{} {:.0}%", say(words), part * 100.0);
                note = match left(since.elapsed().as_secs_f32(), part) {
                    Some(l) => format!("ขั้นนี้เหลือราว {l} อย่าถอด USB จนกว่าจะขึ้นว่าเสร็จ"),
                    None => "อย่าถอด USB จนกว่าจะขึ้นว่าเสร็จ".into(),
                };
                bar = Some(from + part / 2.0);
            }
            At::Stopping => {
                status = "กำลังหยุด…".into();
                note = "อย่าเพิ่งถอด USB".into();
                bar = Some(self.live.value.get("bar").copied().unwrap_or(0.0));
            }
            At::Done { gone } => {
                status = if *gone { "เสร็จแล้ว ถอด USB ได้เลย".into() } else { "เสร็จแล้ว กดเอา USB ออกที่ Windows ก่อนถอด".into() };
                note = "เสียบกับเครื่องที่จะลงไผ่ เปิดเครื่อง แล้วกดปุ่มเลือก USB ซ้ำๆ\nDell Lenovo Acer F12 · HP F9 · Asus F8 หรือ Esc · MSI F11\nถ้าไม่ขึ้น ให้ปิด Secure Boot ใน BIOS ก่อน".into();
                bar = Some(1.0);
            }
            At::Failed(why) => {
                status = "ยังไม่สำเร็จ".into();
                note = why.clone();
            }
        }
        #[cfg(windows)]
        phai_ui::drawn::set_progress(match (&self.at, bar) {
            (At::Working { .. }, Some(b)) => phai_ui::drawn::Progress::Part(b),
            (At::Failed(_), _) => phai_ui::drawn::Progress::Failed,
            _ => phai_ui::drawn::Progress::None,
        });
        self.live.set_text("hint", if choosing { say(&hint) } else { String::new() });
        self.live.set_text("status", say(&status));
        self.live.set_text("note", say(&note));
        self.live.set_text("make", if matches!(self.at, At::Failed(_)) { say("ลองใหม่") } else { say("ทำ USB") });
        self.live.value.insert("bar".into(), bar.unwrap_or(0.0));
        let mut turn = |id: &str, seen: bool, on: bool| {
            if seen { self.live.hidden.remove(id) } else { self.live.hidden.insert(id.into()) };
            if on { self.live.off.remove(id) } else { self.live.off.insert(id.into()) };
        };
        turn("bar", bar.is_some(), true);
        turn("browse", true, choosing);
        turn("make", choosing || matches!(self.at, At::Asking), choosing && ready);
        turn("stop", matches!(self.at, At::Working { .. } | At::Stopping), !matches!(self.at, At::Stopping));
        turn("again", matches!(self.at, At::Done { .. }), true);
        // Never by a slip while the stick is being written: หยุด first.
        turn("close", true, choosing || matches!(self.at, At::Done { .. }));
    }

    fn start(&mut self, job: Job) {
        let (tx, rx) = channel();
        self.stop = Stop::default();
        self.told = Some(rx);
        self.at = At::Asking;
        self.making = Some(job.disk.clone());
        self.show();
        #[cfg(windows)]
        let (stop, window) = (self.stop.clone(), self.window);
        std::thread::spawn(move || {
            #[cfg(windows)]
            job::first(&job, &stop, &tx, |word| job::as_administrator(word, window));
            // Linux: written by this run itself, which then has to be the administrator's (docs/phai-usb.md, step 3).
            #[cfg(not(windows))]
            {
                let last = job::work(&job, |t| tx.send(t).is_ok());
                let _ = tx.send(last);
            }
        });
    }
}

/// How long a step still takes, in words; none while it is too early to say.
fn left(gone: f32, part: f32) -> Option<String> {
    if gone < 3.0 || part < 0.02 {
        return None;
    }
    let s = gone / part * (1.0 - part);
    Some(say(&if s < 50.0 { format!("{} วินาที", ((s / 10.0).ceil() * 10.0) as u32) } else { format!("{} นาที", (s / 60.0).ceil() as u32) }))
}

impl UsbEvents for Usb {
    fn other_language(&mut self, _: &Control) {
        set_english(!english());
        self.speak();
    }
    fn image_chosen(&mut self, _: &Control) {
        let i = self.live.combos.get("image").and_then(|c| c.chosen);
        self.image = i.and_then(|i| self.all_images().get(i).map(|f| f.path.clone())).or(self.image.take());
        self.show();
    }
    fn stick_chosen(&mut self, _: &Control) {
        let i = self.live.combos.get("stick").and_then(|c| c.chosen);
        self.stick = i.and_then(|i| self.sticks().get(i).cloned());
        self.show();
    }
    fn browse(&mut self, _: &Control) {
        phai_ui::drawn::pick_kinds_later(&[(&say("แผ่นติดตั้งของไผ่ (*.iso)"), "*.iso")]);
        self.order = Some(Order::PickFiles { many: false });
    }
    fn make(&mut self, _: &Control) {
        let (Some(i), Some(d)) = (self.chosen_image(), &self.stick) else { return };
        let words = format!("{}\nทุกอย่างใน USB นี้จะหายและเอาคืนไม่ได้\nจากนั้น Windows จะถามสิทธิ์ ให้กด ใช่", stick_words(d));
        let job = Job { image: i.path.clone(), disk: d.clone() };
        self.live.dialog = Some(Dialog { top: 90, ..Dialog::confirm(&say("ลบ USB นี้แล้วทำเป็นตัวติดตั้งไผ่?"), &say(&words), &say("ยกเลิก"), &say("ลบแล้วทำ")) });
        self.asked = Some(job);
    }
    fn stop(&mut self, _: &Control) {
        self.stop.stop();
        self.at = At::Stopping;
        self.show();
    }
    fn again(&mut self, _: &Control) {
        self.at = At::Choosing;
        self.show();
    }
    fn close(&mut self, _: &Control) {
        self.order = Some(Order::Close);
    }
    fn about(&mut self, _: &Control) {
        // Its button is "ok" too, and must answer no question.
        self.asked = None;
        let words = format!("รุ่น {}\n{}\n{}", env!("CARGO_PKG_VERSION"), one_language(phai_ui::license::of(env!("CARGO_PKG_LICENSE")).name), phai_ui::license::COPYRIGHT);
        let mut d = Dialog::alert(&say("ทำ USB ไผ่ · Phai USB"), &say(&words), &say("ปิด"));
        d.buttons.insert(0, ("licence".into(), one_language(phai_ui::license::LINK).into()));
        d.cancel = Some(1);
        d.top = 90;
        self.live.dialog = Some(d);
    }
}

impl Program for Usb {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn one_size(&self) -> bool {
        crate::usb_ui::ONE_SIZE
    }
    fn title(&self) -> Option<String> {
        Some(say(FORM.title))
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
    fn opened(&mut self, window: isize) {
        self.window = window;
    }
    fn order(&mut self) -> Option<Order> {
        self.order.take()
    }
    fn files_chosen(&mut self, paths: Vec<PathBuf>) {
        let Some(p) = paths.first() else { return };
        match find::image_at(p) {
            Ok(f) => {
                self.image = Some(f.path.clone());
                self.own = Some(f);
                self.at = At::Choosing;
            }
            Err(e) => self.live.dialog = Some(Dialog::alert(&say("ใช้ไฟล์นี้ไม่ได้"), &say(&job::thai(&e)), &say("ปิด"))),
        }
        self.show();
    }
    fn dialog(&mut self, id: &str, _: Option<String>) {
        match id {
            "ok" => {
                if let (Some(j), true) = (self.asked.take(), matches!(self.at, At::Choosing | At::Failed(_))) {
                    self.start(j);
                }
            }
            "licence" => {
                phai_ui::license::of(env!("CARGO_PKG_LICENSE")).open();
            }
            _ => self.asked = None,
        }
    }
    fn tick(&mut self) -> bool {
        let news: Vec<News> = self.news.iter().flat_map(|r| r.try_iter()).collect();
        // Of many steps heard at once only the last is drawn.
        let mut told: Vec<Told> = self.told.iter().flat_map(|r| r.try_iter()).collect();
        if told.len() > 1 {
            let last = told.len() - 1;
            told.drain(..last);
        }
        let any = !news.is_empty() || !told.is_empty();
        news.into_iter().for_each(|n| self.hear(n));
        told.into_iter().for_each(|t| self.told(t));
        any
    }
    fn closing(&mut self) {
        self.stop.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_stick::image::Edition;

    pub fn stick(n: u32, gb: u64) -> Disk {
        Disk { path: format!(r"\\.\PhysicalDrive{n}"), name: format!("USB SanDisk {n}"), serial: n.to_string(), bytes: gb * 1_000_000_000, sector: 512, usb: true, removable: true, read_only: false, system: false, volumes: vec!["E:\\".into()] }
    }
    fn image() -> Found {
        Found { path: "phai.iso".into(), edition: Edition::Desktop, version: "1.0.0".into(), bytes: 1_600_000_000 }
    }
    fn click(u: &mut Usb, id: &str) {
        u.clicked(FORM.get(id).unwrap());
    }
    fn can(u: &Usb, id: &str) -> bool {
        !u.live.off.contains(id) && !u.live.hidden.contains(id)
    }

    #[test]
    fn one_stick_is_chosen_by_itself_and_of_two_the_person_chooses() {
        let mut u = Usb::new(false);
        assert!(!can(&u, "make"));
        u.hear(News::Images(vec![image()]));
        u.hear(News::Disks(vec![stick(1, 62)]));
        assert!(can(&u, "make"));
        // Another comes: the choice stays. The chosen one goes: with two left, none is chosen for the person.
        u.hear(News::Disks(vec![stick(1, 62), stick(2, 16), stick(3, 8)]));
        assert_eq!(u.stick, Some(stick(1, 62)));
        u.hear(News::Disks(vec![stick(2, 16), stick(3, 8)]));
        assert!(u.stick.is_none() && !can(&u, "make"));
        u.live.combos.get_mut("stick").unwrap().chosen = Some(1);
        click(&mut u, "stick");
        assert_eq!(u.stick, Some(stick(3, 8)));
        // Too small for the image.
        u.hear(News::Disks(vec![stick(4, 1)]));
        assert!(!can(&u, "make") && u.live.text["hint"].contains("เล็กไป"));
    }

    #[test]
    fn a_hard_disk_is_never_offered_and_the_window_says_why() {
        let mut u = Usb::new(false);
        u.hear(News::Images(vec![image()]));
        let hard = Disk { removable: false, name: "WD Elements".into(), ..stick(1, 1000) };
        u.hear(News::Disks(vec![hard, Disk { system: true, ..stick(0, 500) }]));
        assert!(u.stick.is_none() && !can(&u, "make") && !can(&u, "stick"));
        assert!(u.live.text["hint"].contains("WD Elements"), "{}", u.live.text["hint"]);
    }

    #[test]
    fn the_stick_asked_about_is_the_one_written_or_none() {
        let mut u = Usb::new(false);
        u.hear(News::Images(vec![image()]));
        u.hear(News::Disks(vec![stick(1, 62)]));
        click(&mut u, "make");
        assert!(u.live.dialog.as_ref().unwrap().message.contains("SanDisk 1"));
        // Pulled out, another put in while the question is there: the question goes.
        u.hear(News::Disks(vec![stick(2, 62)]));
        assert!(u.live.dialog.is_none() && u.asked.is_none());
        u.dialog("ok", None);
        assert!(matches!(u.at, At::Choosing));
        // Said no; and About closed starts nothing.
        click(&mut u, "make");
        u.dialog("cancel", None);
        click(&mut u, "about");
        u.dialog("ok", None);
        assert!(matches!(u.at, At::Choosing));
    }

    #[test]
    fn each_step_shows_its_own_buttons() {
        let mut u = Usb::new(false);
        u.hear(News::Images(vec![image()]));
        u.hear(News::Disks(vec![stick(1, 62)]));
        u.told(Told::Step(Step::Writing, 40, 100));
        assert!(can(&u, "stop") && !can(&u, "make") && !can(&u, "stick") && !can(&u, "browse") && !can(&u, "close"));
        assert_eq!((u.live.text["status"].as_str(), u.live.value["bar"]), ("กำลังเขียน 40%", 0.2));
        click(&mut u, "stop");
        u.told(Told::Step(Step::Writing, 41, 100));
        assert!(matches!(u.at, At::Stopping) && !can(&u, "stop"));
        u.told(Told::Stopped);
        assert!(can(&u, "make") && u.live.text["make"] == "ลองใหม่");
        click(&mut u, "about");
        u.dialog("ok", None);
        assert!(matches!(u.at, At::Failed(_)), "closing About starts nothing");
        u.told(Told::Done(true));
        assert!(can(&u, "again") && can(&u, "close") && !can(&u, "make") && !can(&u, "stop"));
        click(&mut u, "again");
        assert!(can(&u, "make") && u.live.text["status"].is_empty());
        u.told(Told::SaidNo);
        assert!(can(&u, "make"));
        click(&mut u, "close");
        assert!(matches!(u.order(), Some(Order::Close)));
    }

    /// Every word the window can show, in English, holds no Thai but the button back to it; and back again.
    #[test]
    fn in_english_no_thai_is_left() {
        use phai_stick::Error::*;
        let mut u = Usb::new(false);
        click(&mut u, "lang");
        let thai = phai_surface::words::has_thai;
        let look = |u: &Usb| {
            for (id, t) in &u.live.text {
                assert!(!thai(t), "{id}: {t}");
            }
            for c in u.live.combos.values() {
                assert!(!c.items.iter().chain(&c.words).any(|t| thai(t)), "{:?}", c.items);
            }
            if let Some(d) = &u.live.dialog {
                assert!(!thai(&d.title) && !thai(&d.message) && !d.buttons.iter().any(|(_, b)| thai(b)), "{} {}", d.title, d.message);
            }
        };
        look(&u);
        for (id, w) in crate::usb_ui::words("en").unwrap() {
            assert!(!w.is_empty() && (!thai(w) || *id == "lang.Text"), "{id}: {w}");
        }
        u.hear(News::Images(vec![image(), Found { path: "s.iso".into(), edition: Edition::Server, ..image() }]));
        look(&u);
        let odd = [stick(1, 1), Disk { name: String::new(), ..stick(1, 62) }, Disk { removable: false, ..stick(1, 900) }, Disk { read_only: true, ..stick(1, 62) }, Disk { bytes: 0, ..stick(1, 0) }];
        for d in odd {
            u.hear(News::Disks(vec![d]));
            look(&u);
        }
        u.hear(News::Disks(vec![stick(1, 62), stick(2, 62)]));
        look(&u);
        u.hear(News::Disks(vec![stick(1, 62)]));
        for id in ["make", "about"] {
            click(&mut u, id);
            look(&u);
            u.dialog("cancel", None);
            u.live.dialog = None;
        }
        u.at = At::Asking;
        u.show();
        look(&u);
        for s in [Step::Checking, Step::Writing, Step::ReadingBack] {
            u.told(Told::Step(s, 40, 100));
            look(&u);
            for gone in [20, 400] {
                if let Some(since) = Instant::now().checked_sub(std::time::Duration::from_secs(gone)) {
                    u.at = At::Working { step: s, at: 40, len: 100, since };
                    u.show();
                    look(&u);
                }
            }
        }
        click(&mut u, "stop");
        look(&u);
        let io = |doing| Io { doing, at: 0, why: "x".into() };
        let all = [Changed, InUse, NotAllowed, TooSmall { image: 2_000_000_000, disk: 1_000_000_000 }, WrongSum, Differs(0), Stopped, io("reading the image"), io("writing")];
        let told = all.iter().map(|e| Told::Failed(job::thai(e))).chain([Told::Stopped, Told::Done(true), Told::Done(false)]);
        for t in told.collect::<Vec<_>>() {
            u.told(t);
            look(&u);
        }
        assert_eq!(u.title().unwrap(), "Phai USB");
        click(&mut u, "lang");
        assert!(thai(&u.live.text["status"]) && thai(&u.title().unwrap()));
    }

    #[test]
    fn the_time_left() {
        assert_eq!(left(1.0, 0.5), None);
        assert_eq!(left(10.0, 0.5).unwrap(), "10 วินาที");
        assert_eq!(left(60.0, 0.25).unwrap(), "3 นาที");
    }
}
