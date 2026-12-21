//! Files and folders asked for - WinForms' OpenFileDialog, SaveFileDialog and FolderBrowserDialog, the
//! same types and calls as phai-ui's on Windows - in Phai's own window over the form (phai-surface's
//! dialog with [`phai_surface::folders`]: the places, up, the folder typed, its folders and files, the
//! file's name and kind, a new folder), reading the disk with std, so the same window serves Phai Desktop
//! and Windows. The program's code waits for the answer as with a message box
//! ([`crate::os::host::wait_for_answer_in`]); where it cannot wait (a window run on the program's own
//! thread) the answer is `None`, as Cancel.
//!
//! What if: a filter written wrong (`Text files`, no `|`) offers every file; an initial folder that is not
//! there starts at the nearest one above it that is (the home folder when none is); a file to open that is
//! not there is said and asked again; a file to save that is there is asked about before it is written over;
//! a name with no extension gets the default (`DefaultExt`) or the kind chosen's; a folder's name typed as the
//! file's goes into it; a name with characters no file may have is refused and asked again.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use phai_surface::folders::{self, Folders};
use phai_surface::{Dialog, DialogPage};

use crate::os::form::{message_box, DialogResult, MessageBoxButtons, MessageBoxIcon};
use crate::os::win::HWND;

thread_local! {
    /// The folder the last file was chosen in: the next window opens there (as Windows remembers it).
    static LAST: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// The kinds of a WinForms filter: `Text files|*.txt;*.md|All files|*.*` as (words, patterns); a filter
/// with no `|` (or none at all): none, so every file is shown.
pub fn kinds(filter: &str) -> Vec<(String, String)> {
    let parts: Vec<&str> = filter.split('|').collect();
    if parts.len() < 2 {
        return Vec::new();
    }
    parts.chunks(2).filter(|c| c.len() == 2 && !c[1].trim().is_empty()).map(|c| (c[0].trim().to_string(), c[1].trim().to_string())).collect()
}

/// Where a window starts: the folder given, else the last one used, else the person's documents.
fn start(initial: &str) -> PathBuf {
    if !initial.trim().is_empty() {
        return PathBuf::from(initial.trim());
    }
    LAST.with(|l| l.borrow().clone()).or_else(|| crate::drawn::Folder::Documents.path()).unwrap_or_else(|| PathBuf::from("."))
}

/// How many rows of folders and files fit the main window (the dialog lies in it): what its other parts
/// leave, `fixed` pixels of the form's, a row 26; from 3 to 10.
fn list_rows(fixed: i32) -> usize {
    let h = crate::os::host::serving().or_else(crate::os::host::main_window).and_then(|w| crate::os::form::with_ctl(w, |c| c.place.h)).unwrap_or(600);
    ((h - fixed) / 26).clamp(3, 10) as usize
}

/// What a window to find a file is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Open,
    Save,
}

/// The extension `p` is given when it has none: `default_ext`, else the kind chosen's first (`*.txt`), never
/// `*.*`'s.
fn with_extension(p: PathBuf, default_ext: &str, kind: Option<&(String, Vec<String>)>) -> PathBuf {
    if p.extension().is_some() {
        return p;
    }
    let ext = default_ext.trim().trim_start_matches('.').to_string();
    let ext = if ext.is_empty() {
        kind.and_then(|k| k.1.first()).and_then(|pat| pat.strip_prefix("*.")).filter(|e| !e.is_empty() && !e.contains(['*', '?'])).unwrap_or("").to_string()
    } else {
        ext
    };
    if ext.is_empty() {
        p
    } else {
        let mut s = p.into_os_string();
        s.push(".");
        s.push(ext);
        PathBuf::from(s)
    }
}

/// A file asked for in Phai's window: `name` in its name's line to begin with. None: cancelled, or the
/// program cannot wait.
fn ask_file(ask: Ask, title: &str, filter: &str, initial: &str, default_ext: &str, name: &str) -> Option<PathBuf> {
    let kinds = kinds(filter);
    let mut f = Folders::for_files(&start(initial), &kinds);
    let mut name = name.to_string();
    let (words, ok) = match ask {
        Ask::Open => ("เปิดไฟล์", "เปิด"),
        Ask::Save => ("บันทึกไฟล์", "บันทึก"),
    };
    let title = if title.trim().is_empty() { words } else { title };
    // asked again (a file not there, written over or not), at most so many times: a person answers each
    for _ in 0..1000 {
        // a file to open needs no new folder; one to save may
        let page = f.rows_fit(&name, list_rows(if ask == Ask::Save { 470 } else { 400 }), ask == Ask::Save).into_iter().fold(DialogPage::new(title), |p, r| p.row(r));
        let d = Dialog::with_pages(title, vec![page], 620, "ยกเลิก", ok);
        let (id, d) = crate::os::host::wait_for_answer_in(d, Some(f.clone()))?;
        if id != "ok" {
            return None;
        }
        // where the window was when it was answered
        let dir = f.chosen(&d);
        f.go(&dir);
        f.kind = d.chosen(folders::KIND).unwrap_or(f.kind);
        name = d.text_of(folders::NAME).unwrap_or_default().trim().to_string();
        let Some(p) = f.file(&d) else { continue };
        if p.is_dir() {
            // a folder's name: into it, the name's line emptied
            f.go(&p);
            name.clear();
            continue;
        }
        let bad = p.file_name().map(|n| n.to_string_lossy().chars().any(|c| folders::BAD.contains(&c) || c.is_control())).unwrap_or(true);
        if bad {
            message_box(HWND(0), "ชื่อไฟล์นี้ใช้ไม่ได้ (ห้าม < > : \" / \\ | ? *)", title, MessageBoxButtons::Ok, MessageBoxIcon::Warning);
            continue;
        }
        let p = match ask {
            Ask::Open => p,
            Ask::Save => with_extension(p, default_ext, f.kinds.get(f.kind)),
        };
        let shown = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match ask {
            Ask::Open if !p.is_file() => {
                message_box(HWND(0), &format!("ไม่พบไฟล์ «{shown}»"), title, MessageBoxButtons::Ok, MessageBoxIcon::Warning);
                continue;
            }
            Ask::Save if p.exists() => {
                if message_box(HWND(0), &format!("มีไฟล์ «{shown}» อยู่แล้ว เขียนทับไหม?"), title, MessageBoxButtons::YesNo, MessageBoxIcon::Question) != DialogResult::Yes {
                    continue;
                }
            }
            _ => {}
        }
        LAST.with(|l| *l.borrow_mut() = p.parent().map(Path::to_path_buf));
        return Some(p);
    }
    None
}

/// WinForms' OpenFileDialog.
#[derive(Clone, Debug, Default)]
pub struct OpenFileDialog {
    pub owner: HWND,
    /// Its id on the form, for its FileOk (not raised on Linux yet).
    pub id: i32,
    pub title: String,
    /// `Text files|*.txt|All files|*.*`.
    pub filter: String,
    pub initial_directory: String,
    pub default_ext: String,
    /// Many files at once: one is chosen in Phai's window for now.
    pub multiselect: bool,
}

impl OpenFileDialog {
    pub fn new(owner: HWND, title: &str, filter: &str, initial_directory: &str, default_ext: &str, multiselect: bool) -> OpenFileDialog {
        OpenFileDialog { owner, id: 0, title: title.into(), filter: filter.into(), initial_directory: initial_directory.into(), default_ext: default_ext.into(), multiselect }
    }
    /// Its id on the form, for its FileOk.
    pub fn with_id(mut self, id: i32) -> OpenFileDialog {
        self.id = id;
        self
    }
    /// The file chosen, or `None` for Cancel.
    pub fn show_dialog(&self) -> Option<PathBuf> {
        ask_file(Ask::Open, &self.title, &self.filter, &self.initial_directory, &self.default_ext, "")
    }
    /// Every file chosen (Multiselect); none for Cancel. One at a time in Phai's window for now.
    pub fn show_dialog_multi(&self) -> Vec<PathBuf> {
        self.show_dialog().into_iter().collect()
    }
}

/// WinForms' SaveFileDialog: asks before writing over a file that is there.
#[derive(Clone, Debug, Default)]
pub struct SaveFileDialog {
    pub owner: HWND,
    /// Its id on the form, for its FileOk (not raised on Linux yet).
    pub id: i32,
    pub title: String,
    pub filter: String,
    pub initial_directory: String,
    pub default_ext: String,
}

impl SaveFileDialog {
    pub fn new(owner: HWND, title: &str, filter: &str, initial_directory: &str, default_ext: &str) -> SaveFileDialog {
        SaveFileDialog { owner, id: 0, title: title.into(), filter: filter.into(), initial_directory: initial_directory.into(), default_ext: default_ext.into() }
    }
    /// Its id on the form, for its FileOk.
    pub fn with_id(mut self, id: i32) -> SaveFileDialog {
        self.id = id;
        self
    }
    pub fn show_dialog(&self) -> Option<PathBuf> {
        self.show_dialog_named("")
    }
    /// With `name` (FileName) in its box to begin with.
    pub fn show_dialog_named(&self, name: &str) -> Option<PathBuf> {
        ask_file(Ask::Save, &self.title, &self.filter, &self.initial_directory, &self.default_ext, name)
    }
}

/// WinForms' FolderBrowserDialog: a folder chosen in Phai's window.
#[derive(Clone, Debug, Default)]
pub struct FolderBrowserDialog {
    pub owner: HWND,
    pub title: String,
    pub initial_directory: String,
}

impl FolderBrowserDialog {
    pub fn new(owner: HWND, title: &str, initial_directory: &str) -> FolderBrowserDialog {
        FolderBrowserDialog { owner, title: title.into(), initial_directory: initial_directory.into() }
    }
    /// The folder shown when its OK is pressed (or a folder typed whole), or `None` for Cancel.
    pub fn show_dialog(&self) -> Option<PathBuf> {
        let f = Folders::new(&start(&self.initial_directory));
        let title = if self.title.trim().is_empty() { "เลือกโฟลเดอร์" } else { self.title.as_str() };
        let page = f.rows_fit("", list_rows(420), true).into_iter().fold(DialogPage::new(title), |p, r| p.row(r));
        let d = Dialog::with_pages(title, vec![page], 620, "ยกเลิก", "เลือก");
        let (id, d) = crate::os::host::wait_for_answer_in(d, Some(f.clone()))?;
        if id != "ok" {
            return None;
        }
        let dir = f.chosen(&d);
        LAST.with(|l| *l.borrow_mut() = Some(dir.clone()));
        Some(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_and_extensions_as_windows_reads_them() {
        assert_eq!(kinds("Text files|*.txt;*.md|All files|*.*"), [("Text files".to_string(), "*.txt;*.md".to_string()), ("All files".to_string(), "*.*".to_string())]);
        assert!(kinds("").is_empty() && kinds("Text files").is_empty(), "no | : every file");
        assert_eq!(kinds("A|*.a|B|").len(), 1, "a kind with no pattern left out");
        let k = ("Text".to_string(), vec!["*.txt".to_string()]);
        let all = ("All".to_string(), vec!["*.*".to_string()]);
        assert_eq!(with_extension(PathBuf::from("a"), "csv", Some(&k)), PathBuf::from("a.csv"), "DefaultExt first");
        assert_eq!(with_extension(PathBuf::from("a"), ".csv", None), PathBuf::from("a.csv"));
        assert_eq!(with_extension(PathBuf::from("a"), "", Some(&k)), PathBuf::from("a.txt"), "else the kind's");
        assert_eq!(with_extension(PathBuf::from("a"), "", Some(&all)), PathBuf::from("a"), "never *.*'s");
        assert_eq!(with_extension(PathBuf::from("a.md"), "csv", Some(&k)), PathBuf::from("a.md"), "one given is kept");
    }
}

/// WinForms' ColorDialog: a colour asked for, as `#rrggbb`. Phai's own box over the window: the colour's
/// words typed (any CSS colour: `#2563eb`, `rgb(37 99 235)`, `teal`), read as the theme reads them; words
/// that are no colour are asked for again. A picker of swatches is still to come.
#[derive(Clone, Copy, Debug, Default)]
pub struct ColorDialog {
    pub owner: HWND,
}

impl ColorDialog {
    pub fn new(owner: HWND) -> ColorDialog {
        ColorDialog { owner }
    }
    /// The colour chosen, as `#rrggbb`, starting at `start` (any CSS colour, or empty); `None` on Cancel.
    pub fn show_dialog(&self, start: &str) -> Option<String> {
        let mut words = phai_theme::parse_color(start).map(|c| c.hex()).unwrap_or_default();
        // a person who keeps typing what is no colour is asked again, a few times, then it is Cancel
        for _ in 0..8 {
            words = crate::os::form::input_box(crate::text::t("Colour (#rrggbb, or its name)"), &words)?;
            if let Some(c) = phai_theme::parse_color(words.trim()) {
                return Some(c.hex());
            }
        }
        None
    }
}

