// บันทึกจอไผ่: a film of the screen (crate::record), joined to the machine: the file, `phai-capture` run as the person,
// the card, the keys. Included into main.rs's `mod desk` as main_share.rs is.

use phai_display::record::{self, Recorder};
use phai_display::record_mark;

const CAPTURE: &str = "/usr/local/bin/phai-capture";

#[derive(Default)]
struct Film {
    on: Option<Recorder>,
    /// Asked from a menu: when to begin (the menu is gone by then).
    due: Option<Instant>,
    /// Its folder, for the space left, and when that was looked at.
    dir: std::path::PathBuf,
    looked: Option<Instant>,
    /// What the card says, in seconds.
    said: u64,
    /// หยุด pressed; what waits is being written.
    saving: bool,
}

impl Desk {
    /// Win+Shift+R, and the menus: begins a film, or ends the one being made.
    fn record_toggle(&mut self) {
        if self.record.on.as_ref().is_some_and(|r| r.on()) {
            self.record_stop();
        } else {
            self.record_start();
        }
    }

    fn record_start(&mut self) {
        if self.goodbye.is_some() {
            return;
        }
        // the desktop of a person signed in alone: never the login page, the installer, a machine only looked at
        if self.login.is_some() || self.bare() {
            return;
        }
        let Some(home) = self.person.as_ref().map(|a| std::path::PathBuf::from(&a.home)) else {
            return self.toast("อัดจอได้เมื่อเข้าสู่ระบบแล้ว".into());
        };
        if self.record.on.is_some() {
            return self.toast("กำลังบันทึกวิดีโอก่อนหน้าให้เสร็จ รอสักครู่".into());
        }
        let folder = phai_sys::home::folder(&home, "XDG_VIDEOS_DIR");
        let dir = if folder.is_dir() { folder } else { home };
        if phai_sys::space(&dir).is_some_and(|(_, free)| free < record::LEAVE * 2) {
            return self.toast("ที่ว่างในดิสก์เหลือน้อย อัดจอไม่ได้".into());
        }
        let name = record::film_name(now_unix());
        let mut c = self.command(CAPTURE);
        {
            use std::os::unix::process::CommandExt;
            extern "C" {
                fn nice(by: i32) -> i32;
            }
            // SAFETY: between fork and exec; nice(2) is async-signal-safe and touches nothing of ours
            unsafe {
                c.pre_exec(|| {
                    nice(5);
                    Ok(())
                });
            }
        }
        let mut child = match c.arg(dir.join(&name)).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("phai-display: {CAPTURE}: {e}");
                return self.toast("อัดจอไม่ได้ เปิดตัวเขียนวิดีโอไม่สำเร็จ".into());
            }
        };
        let Some(to) = child.stdin.take() else { return };
        let card = self.canvas.phys(record_mark::covers(self.w(), self.h()));
        let free = phai_sys::Machine::read().map_or(0, |m| m.memory.available_kib * 1024);
        let r = Recorder::new((self.canvas.w, self.canvas.h), card, record::most(free), name.clone(), to, move || child.wait().map(|s| s.code().unwrap_or(-1)));
        eprintln!("phai-display: a film of the screen begins: {}x{}", self.canvas.w, self.canvas.h);
        self.record = Film { on: Some(r), dir, looked: Some(Instant::now()), ..Film::default() };
        // the whole screen first, and nothing kept from before it
        self.backdrop = None;
        self.full = true;
    }

    fn record_stop(&mut self) {
        if let Some(r) = self.record.on.as_mut().filter(|r| r.on()) {
            r.stop();
            eprintln!("phai-display: the film of the screen ends: {} s, {} frames missed", r.seconds(), r.skipped);
            self.record.saving = true;
            self.backdrop = None;
            self.toast("กำลังบันทึกวิดีโอ…".into());
        }
    }

    /// Now and then: the one asked from a menu, the card's time, the space left, and what came of it.
    fn record_tick(&mut self) {
        if self.record.due.is_some_and(|t| Instant::now() >= t) {
            self.record.due = None;
            self.record_toggle();
        }
        let size = (self.canvas.w, self.canvas.h);
        let over = self.login.is_some() || self.goodbye.is_some();
        let hidden = self.record_hidden();
        let Some(r) = self.record.on.as_mut() else { return };
        if let Some(end) = r.result() {
            let (name, told) = (r.name.clone(), r.on());
            self.record = Film::default();
            self.backdrop = None;
            match end {
                Ok(0) if !told => self.toast(format!("บันทึกวิดีโอหน้าจอแล้ว: {name}")),
                Ok(record::FULL) => self.toast("ดิสก์เต็ม วิดีโอหน้าจอบันทึกได้ไม่ครบ".into()),
                e => {
                    eprintln!("phai-display: the film's writer ended so: {e:?}");
                    self.toast("บันทึกวิดีโอหน้าจอไม่สำเร็จ".into());
                }
            }
            return;
        }
        if !r.on() {
            return;
        }
        // the screen locked, its person gone, or another size of it: the film ends there
        if over || size != r.size() {
            return self.record_stop();
        }
        if self.record.looked.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
            self.record.looked = Some(Instant::now());
            if phai_sys::space(&self.record.dir).is_some_and(|(_, free)| free < record::LEAVE) {
                self.record_stop();
                return self.toast("ที่ว่างในดิสก์เหลือน้อย หยุดอัดจอแล้ว".into());
            }
        }
        r.turn();
        if r.behind() {
            r.shown(&self.canvas.px, Rect::default(), hidden);
        }
        let s = r.seconds();
        if s != self.record.said {
            self.record.said = s;
            self.damage = self.damage.union(&record_mark::covers(self.w(), self.h()));
        }
    }

    /// Whether the screen asks for a secret or shows one: the password's window, the disk's recovery key. Not filmed.
    fn record_hidden(&self) -> bool {
        self.login.is_some()
            || matches!(self.disk.step, phai_display::control_panel::DiskStep::Key(_))
            || self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, SUDO_WIN) && !w.minimized)
    }

    /// How long until this has something to do.
    fn record_wait(&self) -> Option<Duration> {
        let due = self.record.due.map(|t| t.saturating_duration_since(Instant::now()));
        let busy = self.record.on.as_ref().map(|r| Duration::from_millis(if r.behind() { 20 } else { 200 }));
        due.into_iter().chain(busy).min()
    }

    /// The part of the screen just shown, in its pixels.
    fn record_shown(&mut self, changed: Rect) {
        let hidden = self.record.on.is_some() && self.record_hidden();
        if let Some(r) = &mut self.record.on {
            r.shown(&self.canvas.px, changed, hidden);
        }
    }

    /// The screen as just kept for the frames of windows fading (drawn without them in `clip`): without the card too.
    fn record_kept(&mut self, clip: Rect) {
        let changed = self.canvas.phys(clip).intersect(&self.canvas.full());
        if let (Some(r), Some(b)) = (&mut self.record.on, &mut self.backdrop) {
            r.keep_under(&self.canvas.px, changed);
            r.put_under(b);
        }
    }

    /// The card over everything drawn, and the pointer over it; what it covers is kept for the film.
    fn record_overlay(&mut self, cur: Option<&phai_display::cursor::Cursor>) {
        let (w, h, px, py) = (self.w(), self.h(), self.ptr.0 as i32, self.ptr.1 as i32);
        let changed = self.canvas.phys(self.canvas.clip).intersect(&self.canvas.full());
        let Some(r) = self.record.on.as_mut().filter(|r| r.on()) else { return };
        if r.card().intersect(&changed).is_empty() {
            return;
        }
        r.keep_under(&self.canvas.px, changed);
        let s = self.record.said;
        let Desk { canvas, look, .. } = self;
        record_mark::draw(&mut shell::Surface { c: canvas, look }, w, h, s);
        shell::draw_cursor(canvas, cur, px, py);
    }

    /// Presses on the card are the card's: หยุด ends the film. True when taken.
    fn record_input(&mut self, e: &evdev::Event) -> bool {
        if e.kind != EV_KEY || !(0x110..0x118).contains(&e.code) || !self.record.on.as_ref().is_some_and(|r| r.on()) {
            return false;
        }
        match record_mark::hit(self.w(), self.h(), self.ptr.0 as i32, self.ptr.1 as i32) {
            Some(stop) => {
                if stop && e.value == 1 {
                    self.record_stop();
                }
                true
            }
            None => false,
        }
    }
}
