//! Notes: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in notes_ui.rs, which Phai Studio writes from notes.phf.
//!
//! One page, one file: what is typed is saved a second after the typing stops (and when the
//! window closes), so nothing is lost and there is no "save?" to answer. หน้าใหม่ starts the next
//! file beside it (สมุดจด 2.txt, 3...).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::notes_ui::{clicked, NotesEvents, FORM};
use phai_app::Program;
use phai_surface::{Control, Edit, Form, Live};

pub struct Notes {
    live: Live,
    pub file: PathBuf,
    /// Typed and not saved yet: since when.
    changed: Option<Instant>,
}

/// Where notes are kept: the person's เอกสาร folder when there is one, else their home.
pub fn folder() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let docs = home.join("เอกสาร");
    if docs.is_dir() {
        docs
    } else {
        home
    }
}

/// The first of สมุดจด.txt, สมุดจด 2.txt, ... in `dir` that is not there yet (`first`: may be the
/// plain name).
pub fn next_name(dir: &Path, first: bool) -> PathBuf {
    if first && !dir.join("สมุดจด.txt").exists() {
        return dir.join("สมุดจด.txt");
    }
    (2..).map(|n| dir.join(format!("สมุดจด {n}.txt"))).find(|p| !p.exists()).unwrap_or_else(|| dir.join("สมุดจด.txt"))
}

impl Notes {
    /// The notes of `file` (its words read, a new file when it is not there).
    pub fn open(file: PathBuf) -> Notes {
        let text = std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let mut live = Live::default();
        live.edits.insert("page".into(), Edit { caret: 0, ..Edit::new(text) });
        live.focus = Some("page".into());
        let mut n = Notes { live, file, changed: None };
        n.say(if n.text().is_empty() { "หน้าใหม่" } else { "เปิดแล้ว" });
        n
    }

    pub fn text(&self) -> &str {
        self.live.edits.get("page").map(|e| e.text.as_str()).unwrap_or("")
    }

    fn say(&mut self, what: &str) {
        let name = self.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.live.set_text("status", format!("{name} · {what}"));
    }

    /// Writes the page to its file (an empty new page is not written).
    pub fn write(&mut self) {
        if self.text().is_empty() && !self.file.exists() {
            self.changed = None;
            return;
        }
        match std::fs::write(&self.file, self.text()) {
            Ok(()) => self.say("บันทึกแล้ว"),
            Err(e) => self.say(&format!("บันทึกไม่ได้: {e}")),
        }
        self.changed = None;
    }
}

impl NotesEvents for Notes {
    fn new_page(&mut self, _sender: &Control) {
        self.write();
        let dir = self.file.parent().map(Path::to_path_buf).unwrap_or_else(folder);
        self.file = next_name(&dir, false);
        self.live.edits.insert("page".into(), Edit::default());
        self.live.focus = Some("page".into());
        self.say("หน้าใหม่");
    }

    fn save(&mut self, _sender: &Control) {
        self.write();
    }
}

impl Program for Notes {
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

    fn typed(&mut self, _id: &str) {
        self.changed = Some(Instant::now());
        self.say("กำลังพิมพ์…");
    }

    /// A second after the typing stops, the page is saved.
    fn tick(&mut self) -> bool {
        if self.changed.is_some_and(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.write();
            return true;
        }
        false
    }

    fn closing(&mut self) {
        if self.changed.is_some() {
            self.write();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_kept_in_its_file() {
        let dir = std::env::temp_dir().join(format!("phai-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = next_name(&dir, true);
        assert_eq!(first.file_name().unwrap(), "สมุดจด.txt");
        let mut n = Notes::open(first.clone());
        assert_eq!(n.live().text["status"], "สมุดจด.txt · หน้าใหม่");
        n.live_mut().edits.get_mut("page").unwrap().text = "ภาษาไทยพิมพ์ได้".into();
        n.typed("page");
        assert!(!n.tick(), "not yet: the typing has only just stopped");
        n.changed = Some(Instant::now() - Duration::from_secs(2));
        assert!(n.tick());
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "ภาษาไทยพิมพ์ได้");
        // a new page: the next name, and the old one stays
        n.new_page(FORM.get("new_page").unwrap());
        assert_eq!(n.file.file_name().unwrap(), "สมุดจด 2.txt");
        assert_eq!(n.text(), "");
        n.write();
        assert!(!n.file.exists(), "an empty new page is not written");
        let again = Notes::open(first);
        assert_eq!(again.text(), "ภาษาไทยพิมพ์ได้");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
