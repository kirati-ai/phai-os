//! Install: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in install_ui.rs, which Phai Studio writes from install.phf.
//!
//! The program's name, maker and version in the labels, its own icon drawn in the "icon" panel;
//! ติดตั้ง puts it in a box of its own and in the menu, เปิดเลย runs it once, ยกเลิก does nothing.

use crate::install_ui::{clicked, InstallEvents, FORM};
use phai_ui::drawn::Program;
use phai_surface::{Control, Form, Live, Painter, Rect};
use std::time::{Duration, Instant};

/// How long the window stays after the box is ready (the program's own window is opening), and
/// the longest it waits for the box.
const LINGER: Duration = Duration::from_secs(2);
const GIVE_UP: Duration = Duration::from_secs(300);

/// What the person chose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Install,
    OpenNow,
    Cancel,
}

pub struct Install {
    live: Live,
    name: String,
    /// After ติดตั้ง: the file the setup writes when the box is ready, when ติดตั้ง was chosen,
    /// and when that file was seen.
    waiting: Option<(String, Instant, Option<Instant>)>,
    /// The icon, RGBA.
    icon: Option<(usize, usize, Vec<u8>)>,
    pub choice: Option<Choice>,
}

impl Install {
    pub fn new(name: &str, detail: &str, file: &str, installer: bool, icon: Option<(usize, usize, Vec<u8>)>) -> Install {
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::install_ui::sheet();
        live.set_text("title", &format!("ติดตั้ง {name} ไหม"));
        live.set_text("detail", detail);
        live.set_text("file", file);
        if installer {
            live.set_text("note", "ตัวติดตั้งของโปรแกรมจะเปิดขึ้น ทำตามขั้นตอนของมัน แล้วโปรแกรมจะอยู่ในเมนู");
        }
        // the program's own icon in the panel "icon" (Studio draws a picture from the program)
        if let Some((w, h, rgba)) = &icon {
            live.set_image("icon", *w, *h, rgba.clone());
        }
        Install { live, name: name.into(), waiting: None, icon, choice: None }
    }

    /// No ติดตั้ง where a box cannot be made (no Wine): เปิดเลย opens it with สะพานไผ่.
    pub fn no_install(&mut self) {
        self.live.hidden.insert("install".into());
        self.live.set_text("title", &format!("เปิด {} ไหม", self.name));
        self.live.set_text("note", "โปรแกรมจะเปิดจากที่ที่มันอยู่ ไม่ต้องติดตั้ง");
    }

    /// Nobody here can open it yet: the window says so in Thai, with only ปิด.
    pub fn cannot(&mut self, missing: usize) {
        for id in ["install", "open"] {
            self.live.hidden.insert(id.into());
        }
        self.live.set_text("title", &format!("ยังเปิด {} ไม่ได้", self.name));
        self.live.set_text(
            "note",
            &if missing > 0 { format!("เครื่องนี้ยังขาดอีก {missing} อย่างที่โปรแกรมนี้ใช้") } else { "เครื่องนี้ยังเปิดโปรแกรมแบบนี้ไม่ได้".to_string() },
        );
        // an update brings more only while สะพานไผ่ is on the machine (set aside 2026-12-14): no promise without it
        self.live.set_text("note2", if missing > 0 { "เมื่ออัปเดตระบบแล้ว ลองเปิดใหม่ได้" } else { "" });
        self.live.set_text("cancel", "ปิด");
    }

    /// The choice carried out; after ติดตั้ง the window stays, saying what is happening, until the
    /// box is ready (making a new box takes about a minute the first time, with nothing else on
    /// the screen).
    fn choose(&mut self, ch: Choice) {
        self.choice = Some(ch);
        if let Some(tell) = crate::act(ch) {
            self.live.set_text("title", &format!("กำลังเตรียม {}…", self.name));
            self.live.set_text("note", "กำลังสร้างกล่องของโปรแกรม ครั้งแรกใช้เวลาราวหนึ่งนาที");
            self.live.set_text("note2", "เสร็จแล้วโปรแกรมจะเปิดขึ้นเอง และอยู่ในเมนู");
            for id in ["cancel", "open", "install"] {
                self.live.hidden.insert(id.into());
            }
            self.waiting = Some((tell, Instant::now(), None));
        }
    }
}

impl InstallEvents for Install {
    fn install(&mut self, _sender: &Control) {
        self.choose(Choice::Install);
    }
    fn open_now(&mut self, _sender: &Control) {
        self.choose(Choice::OpenNow);
    }
    fn cancel(&mut self, _sender: &Control) {
        self.choose(Choice::Cancel);
    }
}

impl Program for Install {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn one_size(&self) -> bool {
        crate::install_ui::ONE_SIZE
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        // a choice is made once (the buttons are hidden while it waits); the process ending
        // closes the window (phai-app has no "close" for a program yet)
        if self.choice.is_none() {
            clicked(self, c);
        }
    }

    /// Enter is ติดตั้ง (the main button), Escape is ยกเลิก, as in phai-app's dialogs.
    fn key(&mut self, k: phai_ui::drawn::Key) {
        if self.choice.is_some() {
            return;
        }
        match k {
            phai_ui::drawn::Key::Enter => self.choose(Choice::Install),
            phai_ui::drawn::Key::Escape => self.choose(Choice::Cancel),
            _ => {}
        }
    }

    fn tick(&mut self) -> bool {
        let Some((tell, since, ready)) = &mut self.waiting else { return false };
        if ready.is_none() && std::path::Path::new(tell.as_str()).exists() {
            let _ = std::fs::remove_file(tell.as_str());
            *ready = Some(Instant::now());
        }
        if ready.is_some_and(|t| t.elapsed() >= LINGER) || since.elapsed() >= GIVE_UP {
            std::process::exit(0);
        }
        false
    }

    /// A file with no icon of its own: Phai's "window" icon in its place.
    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        if self.icon.is_some() {
            return;
        }
        if let Some(r) = FORM.rect(area, "icon") {
            p.icon("window", r.x + 20, r.y + 20, phai_surface::TEXT);
        }
    }
}
