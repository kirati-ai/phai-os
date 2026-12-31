//! Options: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in options_ui.rs, which Phai Studio writes from options.phf.
//!
//! ตัวเลือก, as Windows' Folder Options: `phai-files --options`, a window of its own. Its ticks are
//! the settings file's (settings.rs); นำไปใช้ and ตกลง write it, and every ไฟล์ window open takes
//! the change; คืนค่าเริ่มต้น ticks the defaults (written with นำไปใช้ or ตกลง).

use std::path::PathBuf;

use crate::options_ui::{clicked, OptionsEvents, FORM};
use crate::settings::Settings;
use phai_ui::drawn::{Order, Program};
use phai_surface::{Control, Dialog, Form, Live};

/// The ticks of the window and the settings they are.
const TICKS: [&str; 6] = ["single_click", "pane", "icons_only", "hidden", "full_path", "ask_trash"];

pub struct Options {
    live: Live,
    home: PathBuf,
    settings: Settings,
    order: Option<Order>,
}

impl Options {
    pub fn open(home: PathBuf) -> Options {
        let mut live = Live::default();
        live.css = crate::options_ui::sheet();
        let settings = Settings::load(&home);
        let mut o = Options { live, home, settings, order: None };
        o.show();
        o
    }

    fn show(&mut self) {
        let s = &self.settings;
        for (id, on) in TICKS.iter().zip([s.single_click, s.pane, s.icons_only, s.hidden, s.full_path, s.ask_trash]) {
            if on {
                self.live.checked.insert(id.to_string());
            } else {
                self.live.checked.remove(*id);
            }
        }
    }

    /// The ticks into the settings, written.
    fn write(&mut self) -> bool {
        let on = |id: &str| self.live.checked.contains(id);
        let s = Settings { single_click: on("single_click"), pane: on("pane"), icons_only: on("icons_only"), hidden: on("hidden"), full_path: on("full_path"), ask_trash: on("ask_trash"), ..self.settings.clone() };
        match s.save(&self.home) {
            Ok(()) => {
                self.settings = s;
                true
            }
            Err(e) => {
                self.live.dialog = Some(Dialog::alert("บันทึกไม่ได้", &crate::fsys::thai_error(&e), "ตกลง"));
                false
            }
        }
    }
}

impl OptionsEvents for Options {
    fn restore(&mut self, _sender: &Control) {
        let view = self.settings.view.clone();
        self.settings = Settings { view, ..Settings::default() };
        self.show();
    }

    fn ok(&mut self, _sender: &Control) {
        if self.write() {
            self.order = Some(Order::Close);
        }
    }

    fn cancel(&mut self, _sender: &Control) {
        self.order = Some(Order::Close);
    }

    fn apply(&mut self, _sender: &Control) {
        self.write();
    }
}

impl Program for Options {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn one_size(&self) -> bool {
        crate::options_ui::ONE_SIZE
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
    fn order(&mut self) -> Option<Order> {
        self.order.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_written_and_restored() {
        let home = std::env::temp_dir().join(format!("phai-files-options-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let mut o = Options::open(home.clone());
        assert!(o.live.checked.is_empty(), "the defaults: nothing ticked");
        o.live.checked.insert("hidden".into());
        o.live.checked.insert("ask_trash".into());
        o.apply(&FORM.controls[0]);
        let s = Settings::load(&home);
        assert!(s.hidden && s.ask_trash && !s.pane);
        o.restore(&FORM.controls[0]);
        assert!(o.live.checked.is_empty());
        o.ok(&FORM.controls[0]);
        assert!(!Settings::load(&home).hidden);
        assert_eq!(o.order(), Some(Order::Close));
        std::fs::remove_dir_all(&home).unwrap();
    }
}
