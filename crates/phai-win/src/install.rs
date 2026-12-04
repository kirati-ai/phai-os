//! Install: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in install_ui.rs, which Phai Studio writes from install.phf.
//!
//! The program's name, maker and version in the labels, its own icon drawn in the "icon" panel;
//! ติดตั้ง puts it in a box of its own and in the menu, เปิดเลย runs it once, ยกเลิก does nothing.

use crate::install_ui::{clicked, InstallEvents, FORM};
use phai_app::Program;
use phai_surface::{Control, Form, Live, Painter, Rect};

/// What the person chose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Install,
    OpenNow,
    Cancel,
}

pub struct Install {
    live: Live,
    /// The icon, RGBA.
    icon: Option<(usize, usize, Vec<u8>)>,
    pub choice: Option<Choice>,
}

impl Install {
    pub fn new(name: &str, detail: &str, file: &str, installer: bool, icon: Option<(usize, usize, Vec<u8>)>) -> Install {
        let mut live = Live::default();
        live.set_text("title", &format!("ติดตั้ง {name} ไหม"));
        live.set_text("detail", detail);
        live.set_text("file", file);
        if installer {
            live.set_text("note", "ตัวติดตั้งของโปรแกรมจะเปิดขึ้น ทำตามขั้นตอนของมัน แล้วโปรแกรมจะอยู่ในเมนู");
        }
        Install { live, icon, choice: None }
    }
}

impl InstallEvents for Install {
    fn install(&mut self, _sender: &Control) {
        self.choice = Some(Choice::Install);
    }
    fn open_now(&mut self, _sender: &Control) {
        self.choice = Some(Choice::OpenNow);
    }
    fn cancel(&mut self, _sender: &Control) {
        self.choice = Some(Choice::Cancel);
    }
}

impl Program for Install {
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
        // The choice is acted on at once and the window ends (phai-app has no "close" for a
        // program yet: the process ending closes it).
        if let Some(ch) = self.choice {
            crate::act(ch);
        }
    }

    /// Enter is ติดตั้ง (the main button), Escape is ยกเลิก, as in phai-app's dialogs.
    fn key(&mut self, k: phai_app::Key) {
        let ch = match k {
            phai_app::Key::Enter => Choice::Install,
            phai_app::Key::Escape => Choice::Cancel,
            _ => return,
        };
        self.choice = Some(ch);
        crate::act(ch);
    }

    fn paint(&mut self, p: &mut dyn Painter, _area: Rect) {
        let Some(c) = FORM.get("icon") else { return };
        let b = c.bounds;
        let dest = Rect { x: b[0], y: b[1], w: b[2], h: b[3] };
        match &self.icon {
            Some((w, h, rgba)) => p.image(rgba, *w, *h, dest),
            None => p.icon("window", b[0] + 20, b[1] + 20, phai_surface::TEXT),
        }
    }
}
