//! Notes: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in notes_ui.rs, which Phai Studio writes from notes.phf.
//!
//! One page, one file: what is typed is saved a second after the typing stops (and when the
//! window closes), so nothing is lost and there is no "save?" to answer. หน้าใหม่ starts the next
//! file beside it (สมุดจด 2.txt, 3...).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::notes_ui::{clicked, menu_named, NotesEvents, FORM};
use phai_app::{Order, Program};
use phai_surface::{Control, Edit, Form, Live, MenuItem};

pub struct Notes {
    live: Live,
    pub file: PathBuf,
    /// Typed and not saved yet: since when.
    changed: Option<Instant>,
    /// What the status row says of the file (หน้าใหม่, บันทึกแล้ว, กำลังพิมพ์…).
    state: String,
    /// What the window is asked to do (ปิดหน้าต่าง).
    order: Option<Order>,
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

/// Where the caret is, as people count: (line, letter in the line), both from 1; a letter is a
/// character (Thai marks count, as Notepad counts them).
pub fn line_and_column(text: &str, caret: usize) -> (usize, usize) {
    let before = &text[..caret.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    (line, col)
}

/// The date and time now in Thailand (UTC+7), as `6/12/2569 13:22` (Buddhist Era), from the
/// seconds since 1970 (days to a date: the proleptic Gregorian calendar's civil-from-days).
pub fn thai_date_time(unix: i64) -> String {
    let t = unix + 7 * 3600;
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{d}/{m}/{} {:02}:{:02}", y + 543, secs / 3600, secs % 3600 / 60)
}

impl Notes {
    /// The notes of `file` (its words read, a new file when it is not there).
    pub fn open(file: PathBuf) -> Notes {
        let text = std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::notes_ui::sheet();
        live.edits.insert("page".into(), Edit { caret: 0, ..Edit::new(text) });
        live.focus = Some("page".into());
        let mut n = Notes { live, file, changed: None, state: String::new(), order: None };
        n.say(if n.text().is_empty() { "หน้าใหม่" } else { "เปิดแล้ว" });
        n
    }

    pub fn text(&self) -> &str {
        self.live.edits.get("page").map(|e| e.text.as_str()).unwrap_or("")
    }

    fn say(&mut self, what: &str) {
        self.state = what.to_string();
        self.show_status();
    }

    /// The status row: where the caret is, how long the page is, the file and its state.
    fn status(&self) -> String {
        let caret = self.live.edits.get("page").map(|e| e.caret).unwrap_or(0);
        let (line, col) = line_and_column(self.text(), caret);
        let name = self.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("บรรทัด {line}, ตัวที่ {col}   ·   {} ตัวอักษร   ·   UTF-8   ·   {name} {}", self.text().chars().count(), self.state)
    }

    /// The status row brought up to date; true when it changed.
    fn show_status(&mut self) -> bool {
        let s = self.status();
        if self.live.text.get("status") == Some(&s) {
            return false;
        }
        self.live.set_text("status", s);
        true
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

    /// The next page, in the next file beside this one (the page before saved first).
    pub fn new_page(&mut self) {
        self.write();
        let dir = self.file.parent().map(Path::to_path_buf).unwrap_or_else(folder);
        self.file = next_name(&dir, false);
        self.live.edits.insert("page".into(), Edit::default());
        self.live.focus = Some("page".into());
        self.say("หน้าใหม่");
    }

    /// Words typed in at the caret, as if typed.
    fn type_in(&mut self, words: &str) {
        if let Some(e) = self.live.edits.get_mut("page") {
            let at = e.caret.min(e.text.len());
            e.text.insert_str(at, words);
            e.caret = at + words.len();
            e.anchor = None;
        }
        self.typed("page");
    }
}

/// No buttons of its own: everything is in its menu bar.
impl NotesEvents for Notes {}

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

    fn menu_named(&self, name: &str) -> Option<Vec<MenuItem>> {
        menu_named(name, self.live.english.is_some())
    }

    /// A row of the menu bar's menus, chosen or by its keys.
    fn menu(&mut self, id: &str) {
        match id {
            "new_page" => self.new_page(),
            "new_window" => {
                self.write();
                let dir = self.file.parent().map(Path::to_path_buf).unwrap_or_else(folder);
                if let Ok(me) = std::env::current_exe() {
                    let _ = std::process::Command::new(me).arg(next_name(&dir, false)).spawn();
                }
            }
            "save" => self.write(),
            "close" => self.order = Some(Order::Close),
            "select_all" => {
                if let Some(e) = self.live.edits.get_mut("page") {
                    e.select_all();
                }
                self.live.focus = Some("page".into());
            }
            "date_time" => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                self.type_in(&thai_date_time(now));
            }
            "status_bar" => {
                if !self.live.hidden.remove("status") {
                    self.live.hidden.insert("status".into());
                }
            }
            _ => {}
        }
    }

    fn order(&mut self) -> Option<Order> {
        self.order.take()
    }

    fn typed(&mut self, _id: &str) {
        self.changed = Some(Instant::now());
        self.say("กำลังพิมพ์…");
    }

    /// A second after the typing stops, the page is saved; the status row follows the caret.
    fn tick(&mut self) -> bool {
        if self.changed.is_some_and(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.write();
            return true;
        }
        self.show_status()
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
        assert!(n.live().text["status"].ends_with("สมุดจด.txt หน้าใหม่"), "{}", n.live().text["status"]);
        n.live_mut().edits.get_mut("page").unwrap().text = "ภาษาไทยพิมพ์ได้".into();
        n.typed("page");
        assert!(!n.tick(), "not yet: the typing has only just stopped");
        n.changed = Some(Instant::now() - Duration::from_secs(2));
        assert!(n.tick());
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "ภาษาไทยพิมพ์ได้");
        // a new page: the next name, and the old one stays
        n.menu("new_page");
        assert_eq!(n.file.file_name().unwrap(), "สมุดจด 2.txt");
        assert_eq!(n.text(), "");
        n.write();
        assert!(!n.file.exists(), "an empty new page is not written");
        let again = Notes::open(first);
        assert_eq!(again.text(), "ภาษาไทยพิมพ์ได้");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn where_the_caret_is() {
        assert_eq!(line_and_column("", 0), (1, 1));
        let t = "ไผ่
ภาษาไทย";
        assert_eq!(line_and_column(t, t.len()), (2, 8), "ภาษาไทย is 7 characters, the caret after them");
        assert_eq!(line_and_column(t, "ไผ่".len()), (1, 4));
    }

    #[test]
    fn the_date_in_thailand() {
        // 2026-12-06 06:22 UTC is 13:22 in Thailand, 2569 BE
        assert_eq!(thai_date_time(1_796_538_120), "6/12/2569 13:22");
        assert_eq!(thai_date_time(0), "1/1/2513 07:00");
    }

    #[test]
    fn the_menu_bar_and_its_keys() {
        let dir = std::env::temp_dir().join(format!("phai-notes-menu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut n = Notes::open(dir.join("สมุดจด.txt"));
        assert_eq!(FORM.bar_menus(n.live()), ["file", "edit", "view"]);
        n.live_mut().edits.get_mut("page").unwrap().text = "ไผ่".into();
        // Ctrl+S is บันทึก's key: saved
        assert!(phai_app::menu_shortcut(&mut n, phai_app::Key::Ctrl('s', false)));
        assert_eq!(std::fs::read_to_string(dir.join("สมุดจด.txt")).unwrap(), "ไผ่");
        // Ctrl+W asks the window to close
        assert!(phai_app::menu_shortcut(&mut n, phai_app::Key::Ctrl('w', false)));
        assert_eq!(n.order(), Some(Order::Close));
        assert!(!phai_app::menu_shortcut(&mut n, phai_app::Key::Ctrl('q', false)), "no row has Ctrl+Q");
        // a click on ไฟล์ opens its menu under it; on it again, it closes
        let area = phai_surface::Rect::new(0, 0, 640, 480);
        let (_, _, name, title) = FORM.bar_hit(area, n.live(), 20, 16).expect("ไฟล์ at the left of the bar");
        assert_eq!(name, "file");
        phai_app::click(&mut n, title.x + 4, title.y + 4);
        assert_eq!(n.live().menu.as_ref().map(|m| m.from.as_str()), Some("file"));
        phai_app::click(&mut n, title.x + 4, title.y + 4);
        assert!(n.live().menu.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
