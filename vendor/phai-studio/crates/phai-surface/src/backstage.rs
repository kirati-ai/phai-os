//! A Backstage (a panel of class `backstage`): the page an office program shows over its whole
//! window when ไฟล์ is clicked, as Word's File page (docs/spec-office.md `Backstage`). A side bar at
//! the left (a back arrow, the pages and commands), and the page shown at the right. The panel's
//! words say what is in the side bar, one item a line:
//!
//! ```text
//! home | หน้าแรก | home          an item: its id, its words, its icon (Studio's colour icons; none: words only)
//! new | สร้าง | file-new
//! -                              a line between groups
//! save | บันทึก
//! >                              what follows stands at the bottom of the side bar
//! options | ตัวเลือก
//! ```
//!
//! The back arrow at the top is always there. Items whose id is a page the Backstage draws itself
//! ([`PAGES`]: `home`, `new`, `open`, `info`) show that page when clicked; any other id is the
//! program's command ([`Press::Command`]).
//! - หน้าแรก (`home`): "สร้าง" and a row of templates (the first a blank page), แม่แบบเพิ่มเติม → (the
//!   `new` page), a search box ค้นหาไฟล์, the tabs ล่าสุด / รายการโปรด (the files pinned), and the files: each
//!   its name, its folder as `D: » Project.Rust » phai-office`, when it changed, a pin; a file that is
//!   gone dim with an × to take it off the list.
//! - สร้าง (`new`): every template, in rows (no scrolling yet: as many rows as fit).
//! - เปิด (`open`): เรียกดู… ([`Press::Browse`]: the program's own way to choose a file), then the files.
//! - ข้อมูล (`info`): the lines the program gives ([`State::info`]: ชื่อ, โฟลเดอร์, ขนาด...).
//! - a page of the program's own ([`Sheet`] in [`State::sheets`], by its item's id): a column of
//!   controls (a big button, number boxes, lines to type in, picks of icon-and-two-line rows that
//!   open a menu, links) and a preview of pages the program draws, as Word's พิมพ์ page ([`sheet`]).
//!
//! What the program gives: [`State`] in [`crate::Live::backstages`] (the templates, the files with
//! their times, the info lines, a note). Opened over the form by [`crate::Form::open_backstage`]
//! (every other control hidden until it closes, so no click, key or wheel reaches them), closed by
//! [`crate::Form::close_backstage`] or its back arrow. Clicks: [`crate::Form::press_backstage`];
//! keys (typing searches): [`crate::Form::backstage_key`]; the wheel: [`crate::Form::scroll`]; the
//! pointer's light: [`crate::Form::hover_keys`]. Only the rows in view are drawn and placed: a list of
//! thousands costs what a page of them does.

use crate::{find, fit, rgba, ribbon, Painter, Picture, Rect, Theme};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

pub mod sheet;
pub use sheet::{Choice, Piece, PieceKind, Preview, Sheet};

/// The pages the Backstage draws itself; any other item is the program's command.
pub const PAGES: [&str; 4] = ["home", "new", "open", "info"];

/// The list's two tabs.
pub const TABS: [&str; 2] = ["ล่าสุด", "รายการโปรด"];

/// The words the Backstage writes itself (Thai first).
const NEW: &str = "สร้าง";
const MORE: &str = "แม่แบบเพิ่มเติม  →";
const SEARCH: &str = "ค้นหาไฟล์";
const NAME: &str = "ชื่อ";
const CHANGED: &str = "วันที่แก้ไข";
/// เปิด's places (Word's): its icon and words; ล่าสุด shows the list, เครื่องนี้ and เรียกดู ask the program.
const OPEN_PLACES: [(&str, &str); 3] = [("recent", "ล่าสุด"), ("this-pc", "เครื่องนี้"), ("file-open", "เรียกดู")];
const GONE: &str = "ไม่พบไฟล์แล้ว";
/// เปิด's list: the link that lets go of every file not pinned (Word's ล้างเอกสารที่ไม่ได้ปักหมุด).
const CLEAR: &str = "ล้างรายการที่ไม่ได้ปักหมุด";
/// สร้าง's first chip: every template.
const ALL_KINDS: &str = "ทั้งหมด";
/// The list's groups (Word's): pinned, then by the day each was opened.
const GROUPS: [&str; 5] = ["ปักหมุด", "วันนี้", "เมื่อวาน", "สัปดาห์นี้", "เก่ากว่านั้น"];
/// The longest search kept (letters).
const SEARCH_MAX: usize = 100;

/// One item of the side bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub words: String,
    pub icon: String,
    /// Items of one group stand together; a line between groups.
    pub group: usize,
    /// At the bottom of the side bar (after a `>` line).
    pub bottom: bool,
}

/// The side bar the panel's words describe.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spec {
    pub items: Vec<Item>,
}

impl Spec {
    /// An item's words (`save`: บันทึก), for the program's notes.
    pub fn words_of(&self, id: &str) -> Option<String> {
        self.items.iter().find(|i| i.id == id).map(|i| i.words.clone())
    }
}

/// Reads the panel's words ([module docs](self)). A line it cannot read is left out; at most 64
/// items (a side bar is never longer than a window).
pub fn parse(text: &str) -> Spec {
    let mut items = Vec::new();
    let (mut group, mut bottom) = (0, false);
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t == "-" {
            group += 1;
            continue;
        }
        if t == ">" {
            group += 1;
            bottom = true;
            continue;
        }
        let mut parts = t.split('|').map(str::trim);
        let id = parts.next().unwrap_or("");
        if id.is_empty() || id.contains(char::is_whitespace) {
            continue;
        }
        let words = parts.next().filter(|w| !w.is_empty()).unwrap_or(id);
        let icon = parts.next().unwrap_or("");
        if items.len() < 64 {
            items.push(Item { id: id.into(), words: words.into(), icon: icon.into(), group, bottom });
        }
    }
    Spec { items }
}

/// A file the program opened or saved lately.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentFile {
    pub path: PathBuf,
    /// When it last changed, in seconds since 1970 (None: not known).
    pub modified: Option<i64>,
    /// Kept in รายการโปรด, and never let go when the list is full.
    pub pinned: bool,
    /// Not there any more: drawn dim, with an × to take it off the list.
    pub gone: bool,
    /// When the program last opened or saved it, in seconds since 1970 (None: not known; its change time is
    /// used): the list's groups by day (วันนี้, เมื่อวาน...).
    pub opened: Option<i64>,
}

impl RecentFile {
    pub fn new(path: impl Into<PathBuf>) -> RecentFile {
        RecentFile { path: path.into(), ..RecentFile::default() }
    }

    /// Its time and whether it is there, read from the disk now (once when the Backstage opens,
    /// never at each frame).
    pub fn look(&mut self) {
        match std::fs::metadata(&self.path) {
            Ok(m) => {
                self.gone = false;
                self.modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
            }
            Err(_) => self.gone = true,
        }
    }

    /// Its name (the whole path when it has none).
    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }

    /// Its folder as Word shows it: `D: » Project.Rust » phai-office`.
    pub fn folder(&self) -> String {
        folder_words(self.path.parent().unwrap_or(Path::new("")))
    }
}

/// A folder's parts joined by » (the root left out: `D: » Project.Rust`, `home » rung`).
pub fn folder_words(dir: &Path) -> String {
    dir.components()
        .filter_map(|c| match c {
            Component::Prefix(p) => Some(p.as_os_str().to_string_lossy().trim_start_matches(r"\\?\").to_string()),
            Component::RootDir => None,
            Component::CurDir => Some(".".into()),
            Component::ParentDir => Some("..".into()),
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
        })
        .collect::<Vec<_>>()
        .join(" » ")
}

/// When something changed, as Word says it: เมื่อสักครู่, 5 นาทีที่แล้ว, 10 ชม. ที่แล้ว, within a week the
/// day and time (พฤ. 04:17), this year the day (6 ธ.ค.), else with the Buddhist year (6 ธ.ค. 2568).
/// Thailand's time ([`crate::when`]).
pub fn ago(now: i64, then: i64) -> String {
    let d = now.saturating_sub(then);
    let w = crate::when::When::from_unix(then);
    if (-120..60).contains(&d) {
        "เมื่อสักครู่".into()
    } else if d < 0 {
        // a clock set wrong, or a file from tomorrow: its day, never "-3 ชม."
        w.day_words()
    } else if d < 3600 {
        format!("{} นาทีที่แล้ว", d / 60)
    } else if d < 86_400 {
        format!("{} ชม. ที่แล้ว", d / 3600)
    } else if d < 7 * 86_400 {
        format!("{} {:02}:{:02}", crate::when::DAYS_SHORT[w.weekday], w.hour, w.minute)
    } else if w.year == crate::when::When::from_unix(now).year {
        format!("{} {}", w.day, crate::when::MONTHS_SHORT[w.month])
    } else {
        w.day_words()
    }
}

/// What the program tells the Backstage, and what it keeps while open.
#[derive(Debug, Clone, Default)]
pub struct State {
    /// The page shown (one of [`PAGES`]; anything else: หน้าแรก).
    pub page: String,
    /// The files, newest first (the program reads and keeps them; [`RecentFile::look`] when it opens).
    pub files: Vec<RecentFile>,
    /// The templates' names, the first a blank document (เอกสารเปล่า).
    pub templates: Vec<String>,
    /// Each template's first page as the program draws it, in the templates' order (any size: drawn to the
    /// card's, its shape kept); a template past the list, or a picture of no size, is drawn as a page of lines.
    pub template_pictures: Vec<Picture>,
    /// ข้อมูล's lines: what, and its words (ชื่อ, โฟลเดอร์, ขนาด, แก้ไขล่าสุด).
    pub info: Vec<(String, String)>,
    /// A line the program says at the page's foot (what was done, what is not there yet).
    pub note: String,
    /// What is typed in the search box: the files whose names have it ([`find`]: Thai without its
    /// marks, the wrong keyboard too).
    pub search: String,
    /// The search box has the keyboard (its caret shows).
    pub searching: bool,
    /// The list's tab: 0 ล่าสุด, 1 รายการโปรด.
    pub tab: usize,
    /// The first row in view.
    pub top: usize,
    /// The time the files' times are counted from (seconds since 1970); None: the clock's. Tests
    /// and pictures give one.
    pub now: Option<i64>,
    /// Shown over the form ([`crate::Form::open_backstage`]).
    pub open: bool,
    /// The controls it hid when it opened, shown again when it closes; and who had the keyboard.
    pub covered: Vec<String>,
    pub focus_was: Option<String>,
    /// The program's own pages, by the side bar item each is the page of ([`Sheet`]).
    pub sheets: Vec<Sheet>,
    /// Each template's kind (หนังสือราชการ, จดหมาย...), in the templates' order: สร้าง shows a chip for each kind
    /// and the cards of the one chosen. Empty: no chips, every card.
    pub template_kinds: Vec<String>,
    /// สร้าง's chip chosen: 0 every template, else the kind of [`State::kinds`] before it.
    pub kind: usize,
}

/// A line of เปิด's list: a group's name, or a file by its place in [`State::files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Group(String),
    File(usize),
}

impl State {
    /// The page shown: one of [`PAGES`].
    pub fn page(&self) -> &str {
        if PAGES.contains(&self.page.as_str()) || self.sheets.iter().any(|s| s.id == self.page) {
            &self.page
        } else {
            "home"
        }
    }

    /// The program's page `id`.
    pub fn sheet(&self, id: &str) -> Option<&Sheet> {
        self.sheets.iter().find(|s| s.id == id)
    }
    pub fn sheet_mut(&mut self, id: &str) -> Option<&mut Sheet> {
        self.sheets.iter_mut().find(|s| s.id == id)
    }
    /// Puts the program's page in (in place of one of the same id).
    pub fn set_sheet(&mut self, sheet: Sheet) {
        match self.sheets.iter_mut().find(|s| s.id == sheet.id) {
            Some(s) => *s = sheet,
            None => self.sheets.push(sheet),
        }
    }
    /// The program's page shown now, if one is.
    pub fn shown_sheet(&self) -> Option<&Sheet> {
        self.sheet(self.page())
    }
    fn shown_sheet_mut(&mut self) -> Option<&mut Sheet> {
        let page = self.page().to_string();
        self.sheet_mut(&page)
    }

    /// The files the list shows, by their place in [`State::files`]: the tab's (all, or the pinned),
    /// those the search finds. Grows with the number of files, never as its square.
    pub fn shown(&self) -> Vec<usize> {
        let q = find::Query::new(&self.search);
        self.files.iter().enumerate().filter(|(_, f)| self.tab == 0 || f.pinned).filter(|(_, f)| q.is_empty() || q.score(&f.name()).is_some()).map(|(i, _)| i).collect()
    }

    /// The templates' kinds, each once, in the order they come.
    pub fn kinds(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for k in self.template_kinds.iter().filter(|k| !k.is_empty()) {
            if !out.contains(k) {
                out.push(k.clone());
            }
        }
        out
    }

    /// The templates สร้าง shows now: those of the chip chosen (every one for ทั้งหมด or a kind not there).
    pub fn templates_shown(&self) -> Vec<usize> {
        let kinds = self.kinds();
        match kinds.get(self.kind.wrapping_sub(1)).filter(|_| self.kind > 0) {
            Some(k) => (0..self.templates.len()).filter(|&i| self.template_kinds.get(i) == Some(k)).collect(),
            None => (0..self.templates.len()).collect(),
        }
    }

    /// เปิด's list as lines (Word's): the files shown ([`State::shown`]), on ล่าสุด with no search in groups:
    /// ปักหมุด first, then วันนี้, เมื่อวาน, สัปดาห์นี้, เก่ากว่านั้น by when each was opened (else changed), each
    /// group's name a line before its files; an empty group is not named. Grows with the files, never as their
    /// square.
    pub fn lines(&self) -> Vec<Line> {
        let shown = self.shown();
        if self.tab != 0 || !self.search.is_empty() {
            return shown.into_iter().map(Line::File).collect();
        }
        let now = self.now();
        let today = crate::when::When::from_unix(now);
        let yesterday = crate::when::When::from_unix(now - 86_400);
        let same = |a: &crate::when::When, b: &crate::when::When| (a.year, a.month, a.day) == (b.year, b.month, b.day);
        let rank = |f: &RecentFile| -> usize {
            if f.pinned {
                return 0;
            }
            let Some(t) = f.opened.or(f.modified) else { return 4 };
            let w = crate::when::When::from_unix(t);
            if same(&w, &today) || t > now {
                1
            } else if same(&w, &yesterday) {
                2
            } else if now - t < 7 * 86_400 {
                3
            } else {
                4
            }
        };
        let mut ranked: Vec<(usize, usize)> = shown.into_iter().map(|i| (rank(&self.files[i]), i)).collect();
        // stable: within a group the list's own order (newest first)
        ranked.sort_by_key(|&(r, _)| r);
        let mut out = Vec::with_capacity(ranked.len() + GROUPS.len());
        let mut last = None;
        for (r, i) in ranked {
            if last != Some(r) {
                out.push(Line::Group(GROUPS[r].to_string()));
                last = Some(r);
            }
            out.push(Line::File(i));
        }
        out
    }

    fn now(&self) -> i64 {
        self.now.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0))
    }
}

/// What a click on the Backstage asks of the program ([`crate::Form::press_backstage`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    /// The back arrow: the Backstage is closed already (the program gives the keyboard back).
    Back,
    /// An item that is not one of [`PAGES`]: its id (save, save_as, print, close...).
    Command(String),
    /// A file of the list (it may be gone since: the program looks).
    OpenFile(PathBuf),
    /// A template, by its place in [`State::templates`].
    Template(usize),
    /// เปิด's เรียกดู…: the program's own way to choose a file.
    Browse,
    /// เปิด's เครื่องนี้: the program's way to choose a file, from the machine's own folders (เอกสาร).
    ThisPc,
    /// A file pinned (true) or let go (false): the program keeps its list.
    Pinned(PathBuf, bool),
    /// A gone file taken off the list: the program keeps its list.
    Forgot(PathBuf),
    /// ล้างรายการที่ไม่ได้ปักหมุด: every file not pinned let go of (the program keeps its list).
    ClearUnpinned,
    /// Nothing for the program: a page or a tab shown, the search box given the keyboard. Draw again.
    Shown,
    /// The program's page `id` ([`Sheet`]) shown from the side bar: the program may fill it again.
    Page(String),
    /// A big button or a link of the program's page: its id.
    Pressed(String),
    /// A number box or a line of the program's page changed (an arrow, a key, Enter), or the
    /// preview's page: its id (the preview's for a page).
    Changed(String),
    /// A pick of the program's page opened its menu ([`crate::Live::menu`]); the row chosen comes to
    /// the program's `menu(id)` as `<pick>=<n>` ([`crate::Form::backstage_choose`]).
    Pick(String),
}

/// A part of the Backstage a click or the pointer can be on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Back,
    /// A side bar item, by its place in [`Spec::items`].
    Side(usize),
    /// A template's card.
    Card(usize),
    /// แม่แบบเพิ่มเติม →.
    More,
    Search,
    Tab(usize),
    /// A file's row, by its place in [`State::files`]; its pin; a gone file's ×.
    Row(usize),
    Pin(usize),
    Forget(usize),
    Browse,
    /// สร้าง's chip of a kind of templates (0 ทั้งหมด); เปิด's ล้างรายการที่ไม่ได้ปักหมุด.
    Kind(usize),
    Clear,
    /// เปิด's places: 0 ล่าสุด (the list), 1 เครื่องนี้ (2 เรียกดู is [`Part::Browse`]).
    Place(usize),
    /// A piece of the program's page ([`Sheet::pieces`]): a heading, words, a button, a pick, a link.
    Piece(usize),
    /// A number box or a line of the program's page, and a number box's arrows (true: up).
    Field(usize),
    Step(usize, bool),
    /// The preview: its page, ◀ and ▶, the page box, the zoom's −, slider, + and whole page.
    Preview,
    Prev,
    Next,
    PageBox,
    ZoomOut,
    ZoomTrack,
    ZoomIn,
    ZoomFit,
}

impl Part {
    /// Its name among the springs (what lights under the pointer).
    pub fn key(&self) -> String {
        match self {
            Part::Back => "back".into(),
            Part::Side(i) => format!("s{i}"),
            Part::Card(i) => format!("c{i}"),
            Part::More => "more".into(),
            Part::Search => "search".into(),
            Part::Tab(i) => format!("tab{i}"),
            Part::Row(i) => format!("r{i}"),
            Part::Pin(i) => format!("p{i}"),
            Part::Forget(i) => format!("x{i}"),
            Part::Browse => "browse".into(),
            Part::Kind(i) => format!("k{i}"),
            Part::Clear => "clear".into(),
            Part::Place(i) => format!("pl{i}"),
            Part::Piece(i) => format!("pc{i}"),
            Part::Field(i) => format!("fd{i}"),
            Part::Step(i, up) => format!("st{i}{}", if *up { "u" } else { "d" }),
            Part::Preview => "pv".into(),
            Part::Prev => "prev".into(),
            Part::Next => "next".into(),
            Part::PageBox => "pagebox".into(),
            Part::ZoomOut => "zout".into(),
            Part::ZoomTrack => "ztrack".into(),
            Part::ZoomIn => "zin".into(),
            Part::ZoomFit => "zfit".into(),
        }
    }
}

/// A drawn Backstage: where it was, and each part's place.
#[derive(Debug, Clone, Default)]
pub struct Placed {
    pub r: Rect,
    pub side: Rect,
    pub parts: Vec<(Rect, Part)>,
    /// Where lines go between the side bar's groups (their y).
    pub lines: Vec<i32>,
    /// The page shown, and its heading's words with their place (x, baseline).
    pub shown: String,
    pub heading: Option<(i32, i32, String)>,
    /// The list's column names' row, and the list itself (rows of [`row_h`]).
    pub header: Option<Rect>,
    pub list: Rect,
    /// The list's groups' names, each where it is drawn.
    pub groups: Vec<(Rect, String)>,
    /// Rows that fit, how many the list has, the first shown.
    pub fit: usize,
    pub count: usize,
    pub top: usize,
    /// ข้อมูล's first line's place.
    pub info: Option<Rect>,
    /// The program's page: its column, how far it is scrolled and may be; the preview's ground,
    /// its view, the page's paper there (the preview's id with it: the program draws on it), the
    /// zoom it is drawn at, and the words `จาก N` with their place.
    pub column: Option<Rect>,
    pub sheet_top: i32,
    pub sheet_most: i32,
    pub preview_area: Option<Rect>,
    pub preview: Option<Rect>,
    pub own: Option<(String, Rect)>,
    pub percent: f32,
    pub of: Option<(i32, i32, String)>,
}

impl Placed {
    /// The part at (x, y): the smallest that holds it (a pin over its row).
    pub fn at(&self, x: i32, y: i32) -> Option<(Rect, Part)> {
        self.parts.iter().filter(|(r, _)| r.contains(x, y)).min_by_key(|(r, _)| r.w as i64 * r.h as i64).cloned()
    }
}

thread_local! {
    /// The side bars read, by their words: read once, not at every frame (at most 16 kept).
    static READ: RefCell<HashMap<String, Rc<Spec>>> = RefCell::new(HashMap::new());
    /// Where each Backstage's parts were drawn last, by the panel's key (at most 64 panels).
    static PLACES: RefCell<HashMap<String, Placed>> = RefCell::new(HashMap::new());
}

/// The side bar of these words, read once.
pub fn spec(text: &str) -> Rc<Spec> {
    READ.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(s) = m.get(text) {
            return s.clone();
        }
        if m.len() >= 16 {
            m.clear();
        }
        let s = Rc::new(parse(text));
        m.insert(text.to_string(), s.clone());
        s
    })
}

/// Where the panel `key`'s parts were drawn last, if it was drawn at `r`.
pub fn placed(key: &str, r: Rect) -> Option<Placed> {
    PLACES.with(|m| m.borrow().get(key).filter(|p| p.r == r).cloned())
}

fn remember(key: &str, placed: Placed) {
    PLACES.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 64 && !m.contains_key(key) {
            m.clear();
        }
        m.insert(key.to_string(), placed);
    });
}

/// Lengths grow with the desktop's text ([`crate::desktop`]): at Windows' 9 pt, as written.
fn k() -> f32 {
    (crate::desktop::text(12.0) / 10.5).clamp(0.6, 4.0)
}
fn u(n: i32) -> i32 {
    (n as f32 * k()).round() as i32
}
fn side_words() -> f32 {
    crate::desktop::text(13.0)
}
fn head_words() -> f32 {
    crate::desktop::text(16.5)
}
/// [`words`], where a name of words shadows it.
fn words_size() -> f32 {
    words()
}

fn words() -> f32 {
    crate::desktop::text(12.5)
}
fn small() -> f32 {
    crate::desktop::text(11.0)
}
/// A file's row.
pub fn row_h() -> i32 {
    u(40)
}
// a page's shape (A4's 1 : 1.41), large enough to see what a template is (the look survey, 2026-12-13)
const CARD_W: i32 = 104;
const CARD_H: i32 = 146;
const CARD_GAP: i32 = 16;
const CARD_NAME: i32 = 22;

/// The baseline of words of `size` in the middle of `r`.
fn base(r: Rect, size: f32) -> i32 {
    r.y + r.h / 2 + (size * 0.36).round() as i32
}

/// Lays the Backstage out in `r`: every part's place, only the rows in view.
pub fn lay_out(p: &mut dyn Painter, r: Rect, spec: &Spec, st: &State) -> Placed {
    let mut pl = Placed { r, ..Placed::default() };
    // a narrow window: the side bar its icons only
    let narrow = r.w < u(560);
    let side_w = if narrow { u(44) } else { u(150) }.clamp(0, r.w.max(0));
    pl.side = Rect::new(r.x, r.y, side_w, r.h);
    let inset = if narrow { u(4) } else { u(8) };
    let (bw, ih) = ((side_w - 2 * inset).max(0), u(30));
    let back = Rect::new(r.x + inset, r.y + u(8), bw.min(u(34)), u(32));
    if back.bottom() <= r.bottom() {
        pl.parts.push((back, Part::Back));
    }
    // the top items down from under the arrow, a line between groups
    let mut y = r.y + u(50);
    let mut group = None;
    for (i, it) in spec.items.iter().enumerate().filter(|(_, it)| !it.bottom) {
        if group.is_some_and(|g| g != it.group) {
            pl.lines.push(y + u(5));
            y += u(11);
        }
        group = Some(it.group);
        let b = Rect::new(r.x + inset, y, bw, ih);
        if b.bottom() <= r.bottom() {
            pl.parts.push((b, Part::Side(i)));
        }
        y += ih + u(2);
    }
    // the bottom ones up from the window's foot, never over the top ones
    let bottom: Vec<usize> = (0..spec.items.len()).filter(|&i| spec.items[i].bottom).collect();
    let mut y = (r.bottom() - u(10) - bottom.len() as i32 * (ih + u(2))).max(y + u(11));
    for i in bottom {
        let b = Rect::new(r.x + inset, y, bw, ih);
        if b.bottom() <= r.bottom() {
            pl.parts.push((b, Part::Side(i)));
        }
        y += ih + u(2);
    }
    // the page
    let page = st.page().to_string();
    pl.shown = page.clone();
    let pad = if r.w - side_w > u(560) { u(36) } else { u(12) };
    let px = r.x + side_w + pad;
    let pw = r.right() - pad - px;
    if pw < u(60) || r.h < u(80) {
        return pl;
    }
    let foot = r.bottom() - if st.note.is_empty() { u(10) } else { u(34) };
    let mut y = r.y + u(14);
    let heading = if page == "home" { NEW.to_string() } else { spec.words_of(&page).unwrap_or_else(|| page.clone()) };
    pl.heading = Some((px, y + u(18), heading.clone()));
    y += u(34);
    let (cw, ch, gap, name) = (u(CARD_W), u(CARD_H), u(CARD_GAP), u(CARD_NAME));
    match page.as_str() {
        "home" => {
            let mw = p.width(MORE, small(), false) as i32 + u(12);
            let hw = p.width(&heading, head_words(), true) as i32;
            if pw >= hw + mw + u(24) {
                pl.parts.push((Rect::new(px + pw - mw, r.y + u(14), mw, u(24)), Part::More));
            }
            if !st.templates.is_empty() && y + ch + name <= foot {
                let n = (((pw + gap) / (cw + gap)).max(1) as usize).min(st.templates.len());
                for i in 0..n {
                    pl.parts.push((Rect::new(px + i as i32 * (cw + gap), y, cw, ch + name), Part::Card(i)));
                }
                y += ch + name + u(16);
            }
            list(p, &mut pl, st, px, pw, y, foot);
        }
        "new" => {
            // the kinds as chips (Word's suggested searches): ทั้งหมด, then each kind; a row that wraps
            let kinds = st.kinds();
            if !kinds.is_empty() && y + u(28) <= foot {
                let (mut x, mut cy) = (px, y);
                for (k, words) in std::iter::once(ALL_KINDS.to_string()).chain(kinds).enumerate() {
                    let w = p.width(&words, words_size(), false) as i32 + u(20);
                    if x > px && x + w > px + pw {
                        x = px;
                        cy += u(32);
                    }
                    if cy + u(28) > foot {
                        break;
                    }
                    pl.parts.push((Rect::new(x, cy, w.min(pw), u(28)), Part::Kind(k)));
                    x += w + u(6);
                }
                y = cy + u(40);
            }
            let per = ((pw + gap) / (cw + gap)).max(1) as usize;
            for (n, i) in st.templates_shown().into_iter().enumerate() {
                let cy = y + (n / per) as i32 * (ch + name + gap);
                if cy + ch + name > foot {
                    break;
                }
                pl.parts.push((Rect::new(px + (n % per) as i32 * (cw + gap), cy, cw, ch + name), Part::Card(i)));
            }
        }
        "open" => {
            // the places (Word's): a column at the left, the list beside it; a narrow page has them in a row above
            let (ph, gap) = (u(46), u(6));
            let parts = [Part::Place(0), Part::Place(1), Part::Browse];
            if pw >= u(560) {
                let cw = u(190);
                for (i, part) in parts.into_iter().enumerate() {
                    let ry = y + i as i32 * (ph + gap);
                    if ry + ph <= foot {
                        pl.parts.push((Rect::new(px, ry, cw, ph), part));
                    }
                }
                list(p, &mut pl, st, px + cw + u(24), pw - cw - u(24), y, foot);
            } else {
                let cw = ((pw - 2 * gap) / 3).max(0);
                if y + ph <= foot {
                    for (i, part) in parts.into_iter().enumerate() {
                        pl.parts.push((Rect::new(px + i as i32 * (cw + gap), y, cw, ph), part));
                    }
                }
                list(p, &mut pl, st, px, pw, y + ph + u(12), foot);
            }
        }
        _ => match st.sheet(&page) {
            Some(sh) => sheet::lay_out(p, &mut pl, sh, px, pw, y, foot, (r.y, r.right(), r.bottom())),
            None => pl.info = Some(Rect::new(px, y, pw, u(26))),
        },
    }
    pl
}

/// The search box, the tabs, the column names and the rows in view, from `y` down to `foot`.
fn list(p: &mut dyn Painter, pl: &mut Placed, st: &State, px: i32, pw: i32, mut y: i32, foot: i32) {
    if y + u(26) > foot {
        return;
    }
    pl.parts.push((Rect::new(px, y, pw.min(u(380)), u(26)), Part::Search));
    y += u(36);
    if y + u(26) > foot {
        return;
    }
    let mut tx = px;
    for (i, w) in TABS.iter().enumerate() {
        let tw = p.width(w, words(), false) as i32 + u(16);
        pl.parts.push((Rect::new(tx, y, tw, u(26)), Part::Tab(i)));
        tx += tw + u(4);
    }
    // ล้างรายการที่ไม่ได้ปักหมุด at the tabs' right, while there is one to let go of
    if st.files.iter().any(|f| !f.pinned) {
        let cw = p.width(CLEAR, small(), false) as i32 + u(12);
        if tx + u(12) + cw <= px + pw {
            pl.parts.push((Rect::new(px + pw - cw, y, cw, u(26)), Part::Clear));
        }
    }
    y += u(32);
    if y + u(22) > foot {
        return;
    }
    pl.header = Some(Rect::new(px, y, pw, u(22)));
    y += u(23);
    let list = Rect::new(px, y, pw, (foot - y).max(0));
    let lines = st.lines();
    let fit = (list.h / row_h()).max(0) as usize;
    let top = st.top.min(lines.len().saturating_sub(fit));
    let rw = pw - if lines.len() > fit { u(10) } else { 0 };
    for (k, line) in lines.iter().skip(top).take(fit).enumerate() {
        let row = Rect::new(px, list.y + k as i32 * row_h(), rw, row_h());
        let i = match line {
            Line::Group(words) => {
                pl.groups.push((row, words.clone()));
                continue;
            }
            Line::File(i) => *i,
        };
        pl.parts.push((row, Part::Row(i)));
        let mark = Rect::new(row.right() - u(30), row.y + (row.h - u(24)) / 2, u(24), u(24));
        if st.files[i].gone {
            pl.parts.push((mark, Part::Forget(i)));
        } else {
            // its pin, and an × beside it to take it off the list (Word's ลบออกจากรายการ)
            pl.parts.push((Rect::new(mark.x - u(28), mark.y, mark.w, mark.h), Part::Forget(i)));
            pl.parts.push((mark, Part::Pin(i)));
        }
    }
    pl.list = list;
    pl.fit = fit;
    pl.count = lines.len();
    pl.top = top;
}

/// What a click at (x, y) does, from where the Backstage was drawn last: a page, a tab, the search
/// box's keyboard and a pin changed here; what the program must do, given. None: not on it.
pub fn press(placed: &Placed, spec: &Spec, st: &mut State, x: i32, y: i32) -> Option<Press> {
    if !placed.r.contains(x, y) {
        return None;
    }
    let Some((_, part)) = placed.at(x, y) else {
        st.searching = false;
        return Some(Press::Shown);
    };
    st.searching = part == Part::Search;
    Some(match part {
        Part::Back => Press::Back,
        Part::Side(i) => {
            let id = spec.items.get(i)?.id.clone();
            if PAGES.contains(&id.as_str()) {
                st.page = id;
                st.top = 0;
                st.note.clear();
                Press::Shown
            } else if st.sheet(&id).is_some() {
                st.page = id.clone();
                st.note.clear();
                Press::Page(id)
            } else {
                Press::Command(id)
            }
        }
        Part::Card(i) => Press::Template(i),
        Part::More => {
            st.page = "new".into();
            st.note.clear();
            Press::Shown
        }
        Part::Search => Press::Shown,
        Part::Tab(i) => {
            st.tab = i;
            st.top = 0;
            Press::Shown
        }
        Part::Row(i) => Press::OpenFile(st.files.get(i)?.path.clone()),
        Part::Pin(i) => {
            let f = st.files.get_mut(i)?;
            f.pinned = !f.pinned;
            Press::Pinned(f.path.clone(), f.pinned)
        }
        Part::Forget(i) => {
            if i >= st.files.len() {
                return Some(Press::Shown);
            }
            let f = st.files.remove(i);
            Press::Forgot(f.path)
        }
        Part::Browse => Press::Browse,
        Part::Kind(k) => {
            st.kind = k;
            Press::Shown
        }
        Part::Clear => {
            st.files.retain(|f| f.pinned);
            st.top = 0;
            Press::ClearUnpinned
        }
        Part::Place(1) => Press::ThisPc,
        Part::Place(_) => Press::Shown,
        part => match st.shown_sheet_mut() {
            Some(sh) => sheet::press(placed, sh, &part, x),
            None => Press::Shown,
        },
    })
}

/// The wheel over the list: `lines` notches (down when positive), two rows a notch. True when it
/// was over the list.
pub fn wheel(placed: &Placed, st: &mut State, x: i32, y: i32, lines: i32) -> bool {
    if let Some(sh) = st.shown_sheet_mut() {
        return sheet::wheel(placed, sh, x, y, lines);
    }
    if !placed.list.contains(x, y) {
        return false;
    }
    scroll_rows(placed, st, lines.saturating_mul(2));
    true
}

fn scroll_rows(placed: &Placed, st: &mut State, rows: i32) {
    let most = placed.count.saturating_sub(placed.fit) as i64;
    st.top = (placed.top as i64 + rows as i64).clamp(0, most) as usize;
}

/// A key while the Backstage is open: letters search (the search box takes the keyboard),
/// Backspace takes one back, ↑ ↓ Home End scroll the list. False: the program's key (Escape, Enter).
pub fn key(placed: Option<&Placed>, st: &mut State, k: crate::EditKey) -> bool {
    typed(placed, st, k).is_some()
}

/// A key while the Backstage is open, as [`key`], saying what changed: on the program's page
/// ([`Sheet`]) typed into its box with the keyboard, or its preview's page turned. None: the
/// program's key.
pub fn typed(placed: Option<&Placed>, st: &mut State, k: crate::EditKey) -> Option<Press> {
    if let Some(sh) = st.shown_sheet_mut() {
        return sheet::key(sh, k);
    }
    list_key(placed, st, k).then_some(Press::Shown)
}

/// The slider of the program's page's preview dragged to `x` (after a press on it). True when it
/// moved.
pub fn drag(placed: &Placed, st: &mut State, x: i32) -> bool {
    st.shown_sheet_mut().is_some_and(|sh| sheet::drag(placed, sh, x))
}

/// The button let go: no slider is dragged any more. True when one was.
pub fn release(st: &mut State) -> bool {
    st.sheets.iter_mut().fold(false, |was, sh| std::mem::replace(&mut sh.sliding, false) | was)
}

fn list_key(placed: Option<&Placed>, st: &mut State, k: crate::EditKey) -> bool {
    use crate::EditKey as K;
    match k {
        K::Char(c) if !c.is_control() => {
            if st.search.chars().count() < SEARCH_MAX {
                st.search.push(c);
            }
            st.searching = true;
            st.top = 0;
            true
        }
        K::Backspace if st.searching || !st.search.is_empty() => {
            st.search.pop();
            st.top = 0;
            true
        }
        K::Up | K::Down | K::Home | K::End => {
            let Some(pl) = placed else { return false };
            let rows = match k {
                K::Up => -1,
                K::Down => 1,
                K::Home => i32::MIN / 2,
                _ => i32::MAX / 2,
            };
            scroll_rows(pl, st, rows);
            true
        }
        _ => false,
    }
}

/// Draws the Backstage in `r`; `lit(part key)` how lit each part is under the pointer. Remembers
/// where every part went, under `key`, for [`placed`].
pub fn draw(p: &mut dyn Painter, r: Rect, spec: &Spec, st: Option<&State>, t: &Theme, key: &str, lit: &dyn Fn(&str) -> f32) {
    let empty = State::default();
    let st = st.unwrap_or(&empty);
    let pl = lay_out(p, r, spec, st);
    p.clip(Some(r));
    // the page: the window's own colour (on Phai's glass, the glass a little darker); the side bar
    // a band of the accent, darker toward the foot
    let page = Rect::new(pl.side.right(), r.y, r.right() - pl.side.right(), r.h);
    if t.glass {
        p.fill(page, rgba(2, 12, 8, 150));
        let (y0, h) = (r.y, r.h.max(1) as f32);
        p.round(pl.side, 0.0, &mut |_, y, _| {
            let k = ((y - y0) as f32 / h).clamp(0.0, 1.0);
            rgba((7.0 - 3.0 * k) as u8, (66.0 - 30.0 * k) as u8, (46.0 - 20.0 * k) as u8, 245)
        });
        p.fill(Rect::new(pl.side.right() - 1, r.y, 1, r.h), crate::look::rim(50));
    } else {
        p.fill(page, Theme::solid(t.window));
        p.fill(pl.side, Theme::solid(ribbon::mix(t.frame, t.accent, 0.12)));
        p.fill(Rect::new(pl.side.right() - 1, r.y, 1, r.h), t.lit(70));
    }
    let line = if t.glass { crate::look::rim(46) } else { t.lit(90) };
    for y in &pl.lines {
        p.fill(Rect::new(pl.side.x + u(14), *y, (pl.side.w - u(28)).max(0), 1), line);
    }
    let now = st.now();
    let date_x = |list: Rect| (list.w >= u(420)).then(|| list.right() - u(160));
    for (pr, part) in &pl.parts {
        let k = lit(&part.key());
        match part {
            Part::Back => {
                if k > 0.01 {
                    p.round(*pr, pr.h as f32 / 2.0, &mut |_, _, _| t.lit((40.0 * k.min(1.2)) as u8));
                }
                ribbon::draw_icon(p, "go-back", pr.x + (pr.w - u(24)) / 2, pr.y + (pr.h - u(24)) / 2, u(24), t.text, false);
            }
            Part::Side(i) => {
                let Some(it) = spec.items.get(*i) else { continue };
                let on = it.id == pl.shown;
                if on {
                    p.round(*pr, 6.0, &mut |_, _, _| t.lit(54));
                    p.round(Rect::new(pr.x, pr.y + u(7), u(3), pr.h - u(14)), 1.5, &mut |_, _, _| Theme::solid(t.accent));
                } else if k > 0.01 {
                    p.round(*pr, 6.0, &mut |_, _, _| t.lit((32.0 * k.min(1.2)) as u8));
                }
                let narrow = pr.w < u(80);
                let mut x = pr.x + u(10);
                if !it.icon.is_empty() {
                    let ix = if narrow { pr.x + (pr.w - u(18)) / 2 } else { x };
                    ribbon::draw_icon(p, &it.icon, ix, pr.y + (pr.h - u(18)) / 2, u(18), t.text, false);
                    x += u(26);
                    if narrow {
                        continue;
                    }
                }
                let s = fit(p, &it.words, side_words(), false, (pr.right() - x - u(4)) as f32);
                p.text(&s, side_words(), x, base(*pr, side_words()), t.text, false);
            }
            Part::Card(i) => draw_card(p, *pr, st.templates.get(*i).map(String::as_str).unwrap_or(""), *i, st.template_pictures.get(*i), k, t),
            Part::More => {
                let c = ribbon::mix(t.accent, t.text, 0.2 * k.min(1.0));
                let w = p.text(MORE, small(), pr.x + u(6), base(*pr, small()), c, false) as i32;
                if k > 0.01 {
                    p.fill(Rect::new(pr.x + u(6), base(*pr, small()) + 2, w, 1), Theme::solid(c));
                }
            }
            Part::Search => {
                let (fr, fg, fb) = t.field;
                let rim = if st.searching { Theme::solid(t.accent) } else if k > 0.01 { rgba(t.accent.0, t.accent.1, t.accent.2, 160) } else { rgba(t.rim.0, t.rim.1, t.rim.2, 90) };
                let fill = rgba(fr, fg, fb, t.field_a.max(140));
                p.round(*pr, 6.0, &mut |_, _, d| if d > -1.1 { rim } else { fill });
                ribbon::draw_icon(p, "find", pr.x + u(8), pr.y + (pr.h - u(16)) / 2, u(16), t.text, false);
                let x = pr.x + u(30);
                let room = (pr.right() - x - u(8)) as f32;
                if st.search.is_empty() {
                    let s = fit(p, SEARCH, words(), false, room);
                    p.text(&s, words(), x, base(*pr, words()), t.dim, false);
                    if st.searching {
                        p.fill(Rect::new(x, pr.y + u(6), 1, pr.h - u(12)), Theme::solid(t.accent));
                    }
                } else {
                    // the end of what is typed in view (the caret is there)
                    let s = tail(p, &st.search, words(), room - 4.0);
                    let w = p.text(&s, words(), x, base(*pr, words()), t.text, false) as i32;
                    if st.searching {
                        p.fill(Rect::new(x + w + 1, pr.y + u(6), 1, pr.h - u(12)), Theme::solid(t.accent));
                    }
                }
            }
            Part::Tab(i) => {
                let on = st.tab == *i;
                if k > 0.01 && !on {
                    p.round(*pr, 5.0, &mut |_, _, _| t.lit((30.0 * k.min(1.2)) as u8));
                }
                let w = p.width(TABS[*i], words(), false) as i32;
                let x = pr.x + (pr.w - w) / 2;
                p.text(TABS[*i], words(), x, base(*pr, words()), if on { t.text } else { t.dim }, false);
                if on {
                    p.round(Rect::new(x - 2, pr.bottom() - 3, w + 4, 3), 1.5, &mut |_, _, _| Theme::solid(t.accent));
                }
            }
            Part::Row(i) => {
                let Some(f) = st.files.get(*i) else { continue };
                if k > 0.01 {
                    p.round(*pr, 6.0, &mut |_, _, _| t.lit((30.0 * k.min(1.2)) as u8));
                }
                ribbon::draw_icon(p, "document", pr.x + u(8), pr.y + (pr.h - u(24)) / 2, u(24), t.text, f.gone);
                let x = pr.x + u(42);
                let right = date_x(pl.list).unwrap_or(pr.right() - u(36)) - u(12);
                let ink = if f.gone { ribbon::mix(t.dim, t.window, 0.35) } else { t.text };
                let name = fit(p, &f.name(), words(), false, (right - x) as f32);
                p.text(&name, words(), x, pr.y + u(17), ink, false);
                let folder = if f.gone { format!("{GONE} · {}", f.folder()) } else { f.folder() };
                let folder = fit(p, &folder, small(), false, (right - x) as f32);
                p.text(&folder, small(), x, pr.y + u(32), if f.gone { ink } else { t.dim }, false);
                if let (Some(dx), Some(m)) = (date_x(pl.list), f.modified.filter(|_| !f.gone)) {
                    let s = fit(p, &ago(now, m), words(), false, (pr.right() - u(40) - dx) as f32);
                    p.text(&s, words(), dx, base(*pr, words()), t.dim, false);
                }
            }
            Part::Pin(i) => {
                let pinned = st.files.get(*i).is_some_and(|f| f.pinned);
                let row = lit(&Part::Row(*i).key());
                if k > 0.01 {
                    p.round(*pr, 5.0, &mut |_, _, _| t.lit((44.0 * k.min(1.2)) as u8));
                }
                if pinned || row > 0.01 || k > 0.01 {
                    ribbon::draw_icon(p, "pin", pr.x + (pr.w - u(16)) / 2, pr.y + (pr.h - u(16)) / 2, u(16), t.text, !pinned);
                }
            }
            Part::Forget(i) => {
                // a file still there: its × only while its row is pointed at (a gone one's always)
                let gone = st.files.get(*i).is_some_and(|f| f.gone);
                let row = lit(&Part::Row(*i).key());
                if k > 0.01 {
                    p.round(*pr, 5.0, &mut |_, _, _| t.lit((44.0 * k.min(1.2)) as u8));
                }
                if gone || row > 0.01 || k > 0.01 {
                    cross(p, *pr, Theme::solid(if k > 0.01 { t.text } else { t.dim }));
                }
            }
            Part::Kind(i) => {
                let on = st.kind == *i || (*i == 0 && st.kind > st.kinds().len());
                let words = if *i == 0 { ALL_KINDS.to_string() } else { st.kinds().get(i - 1).cloned().unwrap_or_default() };
                let fill = if on { rgba(t.accent.0, t.accent.1, t.accent.2, 60) } else { t.lit((18.0 + 30.0 * k.min(1.2)) as u8) };
                let rim = if on { Theme::solid(t.accent) } else { rgba(t.rim.0, t.rim.1, t.rim.2, 90) };
                p.round(*pr, (pr.h / 2) as f32, &mut |_, _, d| if d > -1.1 { rim } else { fill });
                let s = fit(p, &words, words_size(), on, (pr.w - u(12)) as f32);
                let w = p.width(&s, words_size(), on) as i32;
                p.text(&s, words_size(), pr.x + (pr.w - w) / 2, base(*pr, words_size()), t.text, on);
            }
            Part::Clear => {
                let c = ribbon::mix(t.accent, t.text, 0.2 * k.min(1.0));
                let w = p.text(CLEAR, small(), pr.x + u(6), base(*pr, small()), c, false) as i32;
                if k > 0.01 {
                    p.fill(Rect::new(pr.x + u(6), base(*pr, small()) + 2, w, 1), Theme::solid(c));
                }
            }
            Part::Browse | Part::Place(_) => {
                let i = match part {
                    Part::Place(i) => (*i).min(1),
                    _ => 2,
                };
                // ล่าสุด is the place shown: lit, the accent's bar at its left, as a side bar item chosen
                let chosen = i == 0;
                if chosen || k > 0.01 {
                    let a = if chosen { 34.0 + 20.0 * k.min(1.0) } else { 30.0 * k.min(1.2) };
                    p.round(*pr, 6.0, &mut |_, _, _| t.lit(a as u8));
                }
                if chosen {
                    p.fill(Rect::new(pr.x, pr.y + u(8), u(3), pr.h - u(16)), rgba(t.accent.0, t.accent.1, t.accent.2, 255));
                }
                let (icon, w) = OPEN_PLACES[i];
                let isz = u(26);
                ribbon::draw_icon(p, icon, pr.x + u(12), pr.y + (pr.h - isz) / 2, isz, t.text, false);
                let s = fit(p, w, words(), chosen, (pr.w - u(52)) as f32);
                p.text(&s, words(), pr.x + u(48), base(*pr, words()), t.text, chosen);
            }
            // the program's page: drawn by [`sheet::draw`] below
            _ => {}
        }
    }
    // the list's groups' names: small, bold, dim, a faint line under each (Word's วันนี้, เมื่อวาน)
    for (gr, words) in &pl.groups {
        let s = fit(p, words, small(), true, (gr.w - u(16)) as f32);
        p.text(&s, small(), gr.x + u(8), gr.bottom() - u(12), t.dim, true);
        p.fill(Rect::new(gr.x + u(8), gr.bottom() - u(6), gr.w - u(16), 1), t.lit(40));
    }
    if let Some((x, y, w)) = &pl.heading {
        let s = fit(p, w, head_words(), true, (r.right() - x - u(12)) as f32);
        p.text(&s, head_words(), *x, *y, t.text, true);
    }
    if let Some(h) = pl.header {
        let ink = t.dim;
        // the columns' names as large as the rows' words (a small grey was hard to read)
        p.text(NAME, words(), h.x + u(42), base(h, words()), ink, false);
        if let Some(dx) = date_x(pl.list) {
            p.text(CHANGED, words(), dx, base(h, words()), ink, false);
        }
        p.fill(Rect::new(h.x, h.bottom(), h.w, 1), line);
        if pl.count == 0 && pl.list.h >= u(30) {
            let say = if !st.search.is_empty() {
                format!("ไม่พบไฟล์ที่ชื่อมี «{}»", st.search)
            } else if st.tab == 1 {
                "ยังไม่มีไฟล์ที่ปักหมุดไว้: ชี้ที่ไฟล์แล้วคลิกหมุด เพื่อให้อยู่ที่นี่".into()
            } else {
                "ยังไม่มีไฟล์ที่เปิดล่าสุด: เปิดหรือบันทึกเอกสาร แล้วจะอยู่ที่นี่".into()
            };
            let s = fit(p, &say, words(), false, (pl.list.w - u(16)) as f32);
            p.text(&s, words(), pl.list.x + u(8), pl.list.y + u(24), t.dim, false);
        }
        // the scroll bar: where the rows in view are among them all
        if pl.count > pl.fit && pl.fit > 0 {
            let l = pl.list;
            let track = Rect::new(l.right() - u(5), l.y, u(4), l.h);
            p.round(track, 2.0, &mut |_, _, _| t.lit(22));
            let th = ((l.h as i64 * pl.fit as i64 / pl.count as i64) as i32).max(u(20)).min(l.h);
            let most = (pl.count - pl.fit) as i64;
            let ty = l.y + ((l.h - th) as i64 * pl.top as i64 / most.max(1)) as i32;
            p.round(Rect::new(track.x, ty, track.w, th), 2.0, &mut |_, _, _| t.lit(90));
        }
    }
    if let Some(first) = pl.info {
        if st.info.is_empty() {
            p.text("ยังไม่มีข้อมูลของเอกสารนี้", words(), first.x, base(first, words()), t.dim, false);
        }
        let label = u(130).min(first.w / 3);
        for (n, (what, value)) in st.info.iter().enumerate() {
            let row = Rect::new(first.x, first.y + n as i32 * first.h, first.w, first.h);
            if row.bottom() > r.bottom() - u(10) {
                break;
            }
            let a = fit(p, what, words(), false, (label - u(8)) as f32);
            p.text(&a, words(), row.x, base(row, words()), t.dim, false);
            let b = fit(p, value, words(), false, (row.w - label) as f32);
            p.text(&b, words(), row.x + label, base(row, words()), t.text, false);
        }
    }
    if let Some(sh) = st.shown_sheet() {
        sheet::draw(p, &pl, sh, t, lit);
    }
    if !st.note.is_empty() {
        let x = pl.side.right() + u(16);
        let s = fit(p, &st.note, words(), false, (r.right() - x - u(12)) as f32);
        p.text(&s, words(), x, r.bottom() - u(14), t.accent, false);
    }
    p.clip(None);
    remember(key, pl);
}

/// The end of `s` that fits in `max` (what is typed last, where the caret is), cut at a letter with
/// its marks.
pub(crate) fn tail(p: &mut dyn Painter, s: &str, size: f32, max: f32) -> String {
    if p.width(s, size, false) <= max {
        return s.to_string();
    }
    let starts: Vec<usize> = s.char_indices().filter(|(_, c)| !matches!(*c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)).map(|(i, _)| i).collect();
    // the longest end that fits, found by halving
    let (mut lo, mut hi) = (0usize, starts.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if p.width(&s[starts[mid]..], size, false) <= max {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    starts.get(lo).map(|&i| s[i..].to_string()).unwrap_or_default()
}

/// A small ×.
pub(crate) fn cross(p: &mut dyn Painter, r: Rect, color: u32) {
    let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
    for d in -4..=4 {
        p.fill(Rect::new(cx + d, cy + d, 2, 2), color);
        p.fill(Rect::new(cx + d, cy - d, 2, 2), color);
    }
}

/// A template's card: a sheet of paper (the first blank, the others with lines of words), its name
/// under it.
fn draw_card(p: &mut dyn Painter, r: Rect, name: &str, n: usize, pic: Option<&Picture>, k: f32, t: &Theme) {
    let sheet = Rect::new(r.x, r.y, r.w, u(CARD_H));
    let rim = if k > 0.01 { rgba(t.accent.0, t.accent.1, t.accent.2, (120.0 + 120.0 * k.min(1.0)) as u8) } else { rgba(0, 0, 0, 50) };
    let width = if k > 0.01 { -2.2 } else { -1.2 };
    p.round(sheet, 3.0, &mut |_, _, d| if d > width { rim } else { rgba(252, 253, 252, 255) });
    let inside = sheet.grow(-2);
    if let Some((rgba_px, w, h)) = pic.filter(|q| q.w > 0 && q.h > 0 && q.rgba.len() >= q.w * q.h * 4).and_then(|q| fitted(q, inside.w, inside.h)) {
        // the program's page, its shape kept, in the middle of the card
        let dest = Rect::new(inside.x + (inside.w - w as i32) / 2, inside.y + (inside.h - h as i32) / 2, w as i32, h as i32);
        p.image(&rgba_px, w, h, dest);
    } else if n > 0 {
        // a page with words: a title, then lines
        let ink = rgba(150, 165, 158, 255);
        let (x, w) = (sheet.x + u(10), sheet.w - u(20));
        p.fill(Rect::new(x, sheet.y + u(14), w * 2 / 3, u(4)), rgba(5, 150, 105, 255));
        for l in 0..7 {
            let lw = if l % 3 == 2 { w * 3 / 5 } else { w };
            p.fill(Rect::new(x, sheet.y + u(28) + l * u(9), lw, 2), ink);
        }
    }
    let s = fit(p, name, small(), false, (r.w + u(CARD_GAP) - u(4)) as f32);
    let w = p.width(&s, small(), false) as i32;
    p.text(&s, small(), r.x + (r.w - w) / 2, sheet.bottom() + u(15), t.text, false);
}

thread_local! {
    /// The templates' pictures made the cards' size, by the picture and that size: made once, not at every
    /// frame; at most 32 kept (the scale changed many times clears it).
    static FITTED: RefCell<HashMap<(usize, usize, usize), Rc<Vec<u8>>>> = RefCell::new(HashMap::new());
}

/// `pic` made as large as fits `w` x `h`, its shape kept (each pixel the average of those it covers): its
/// pixels and size. None for a room of no size.
fn fitted(pic: &Picture, w: i32, h: i32) -> Option<(Rc<Vec<u8>>, usize, usize)> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let s = (w as f32 / pic.w as f32).min(h as f32 / pic.h as f32);
    let (tw, th) = (((pic.w as f32 * s).round() as usize).max(1), ((pic.h as f32 * s).round() as usize).max(1));
    let key = (pic.rgba.as_ptr() as usize, tw, th);
    if let Some(px) = FITTED.with(|c| c.borrow().get(&key).cloned()) {
        return Some((px, tw, th));
    }
    let mut out = vec![0u8; tw * th * 4];
    for y in 0..th {
        let (y0, y1) = (y * pic.h / th, ((y + 1) * pic.h / th).max(y * pic.h / th + 1).min(pic.h));
        for x in 0..tw {
            let (x0, x1) = (x * pic.w / tw, ((x + 1) * pic.w / tw).max(x * pic.w / tw + 1).min(pic.w));
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = (sy * pic.w + sx) * 4;
                    for c in 0..4 {
                        sum[c] += u32::from(pic.rgba[i + c]);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)).max(1) as u32;
            let o = (y * tw + x) * 4;
            for c in 0..4 {
                out[o + c] = (sum[c] / n) as u8;
            }
        }
    }
    let px = Rc::new(out);
    FITTED.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 32 {
            c.clear();
        }
        c.insert(key, px.clone());
    });
    Some((px, tw, th))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A template's picture is made the card's size, its shape kept, once; a picture of no size or too few
    /// pixels is drawn as the page of lines (nothing panics).
    #[test]
    fn a_template_s_picture_is_fitted_to_its_card_once() {
        let pic = Picture::new(200, 400, vec![200u8; 200 * 400 * 4]);
        let (px, w, h) = fitted(&pic, 100, 146).unwrap();
        assert_eq!((w, h), (73, 146), "as tall as fits, its shape kept");
        assert!(px.iter().all(|&v| v == 200), "the average of equal pixels is them");
        let again = fitted(&pic, 100, 146).unwrap();
        assert!(Rc::ptr_eq(&px, &again.0), "made once");
        assert!(fitted(&pic, 0, 10).is_none());
        let mut p = Mono::default();
        let bad = Picture::new(10, 10, vec![0u8; 4]);
        draw_card(&mut p, Rect::new(0, 0, 104, 180), "จดหมาย", 1, Some(&bad), 0.0, &Theme::default());
        draw_card(&mut p, Rect::new(0, 0, 104, 180), "จดหมาย", 1, Some(&pic), 1.0, &Theme::default());
    }

    /// Measures words as 7 pixels a letter and keeps what is written.
    #[derive(Default)]
    struct Mono {
        words: Vec<String>,
    }

    impl Painter for Mono {
        fn fill(&mut self, _: Rect, _: u32) {}
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
            self.words.push(s.to_string());
            self.width(s, size, b)
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
    }

    const WORDS: &str = "
home | หน้าแรก | home
new | สร้าง | file-new
open | เปิด | file-open
share | แชร์ | share
-
info | ข้อมูล
save | บันทึก
save_as | บันทึกเป็น
print | พิมพ์
close | ปิด
>
account | บัญชี
options | ตัวเลือก
";

    fn files(n: usize) -> Vec<RecentFile> {
        (0..n).map(|i| RecentFile { path: PathBuf::from(format!("D:/งาน/ปี {}/เอกสาร {i}.docx", i % 7)), modified: Some(1_765_000_000 - i as i64 * 3600), pinned: i % 10 == 0, gone: i == 3, opened: None }).collect()
    }

    fn state(n: usize) -> State {
        State { files: files(n), templates: vec!["เอกสารเปล่า".into(), "จดหมาย".into(), "รายงาน".into()], now: Some(1_765_000_000), ..State::default() }
    }

    fn drawn(r: Rect, st: &State, key: &str) -> (Placed, Mono) {
        let mut p = Mono::default();
        draw(&mut p, r, &parse(WORDS), Some(st), &Theme::default(), key, &|_| 0.0);
        (placed(key, r).expect("remembered"), p)
    }

    fn find_part(pl: &Placed, part: &Part) -> Rect {
        pl.parts.iter().find(|(_, p)| p == part).map(|(r, _)| *r).unwrap_or_else(|| panic!("{part:?} not placed: {:?}", pl.parts))
    }

    fn click(pl: &Placed, st: &mut State, part: &Part) -> Option<Press> {
        let r = find_part(pl, part);
        press(pl, &parse(WORDS), st, r.x + r.w / 2, r.y + r.h / 2)
    }

    #[test]
    fn the_words_say_the_side_bar() {
        let s = parse(WORDS);
        assert_eq!(s.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["home", "new", "open", "share", "info", "save", "save_as", "print", "close", "account", "options"]);
        assert_eq!((s.items[0].words.as_str(), s.items[0].icon.as_str()), ("หน้าแรก", "home"));
        assert_eq!(s.items[4].icon, "", "words only");
        assert!(s.items[3].group < s.items[4].group, "a line between");
        assert!(s.items[9].bottom && !s.items[8].bottom);
        assert_eq!(s.words_of("save_as").as_deref(), Some("บันทึกเป็น"));
        // what if: odd lines are left out, an id alone is its own words, too many are cut
        let odd = parse("# a note\n  | no id\nhas space | x\nonly\n-\n-\n>\n");
        assert_eq!(odd.items.len(), 1);
        assert_eq!(odd.items[0].words, "only");
        assert_eq!(parse(&"a | ก\n".repeat(500)).items.len(), 64);
    }

    #[test]
    fn each_part_s_click() {
        let r = Rect::new(0, 0, 1360, 800);
        let mut st = state(20);
        let (pl, p) = drawn(r, &st, "t.each");
        assert!(p.words.iter().any(|w| w == "สร้าง") && p.words.iter().any(|w| w == "ค้นหาไฟล์"), "{:?}", p.words);
        assert!(p.words.iter().any(|w| w == "เอกสาร 0.docx") && p.words.iter().any(|w| w == "D: » งาน » ปี 0"), "{:?}", p.words);
        assert_eq!(click(&pl, &mut st, &Part::Back), Some(Press::Back));
        assert_eq!(click(&pl, &mut st, &Part::Side(5)), Some(Press::Command("save".into())));
        assert_eq!(click(&pl, &mut st, &Part::Side(10)), Some(Press::Command("options".into())), "the bottom group");
        assert_eq!(click(&pl, &mut st, &Part::Card(0)), Some(Press::Template(0)));
        assert_eq!(click(&pl, &mut st, &Part::Row(1)), Some(Press::OpenFile(st.files[1].path.clone())));
        // a pin: the row's own, turned
        assert_eq!(click(&pl, &mut st, &Part::Pin(1)), Some(Press::Pinned(st.files[1].path.clone(), true)));
        assert!(st.files[1].pinned);
        // a gone file: its × takes it off
        let gone = st.files[3].path.clone();
        assert_eq!(click(&pl, &mut st, &Part::Forget(3)), Some(Press::Forgot(gone)));
        assert_eq!(st.files.len(), 19);
        // the search box takes the keyboard; anything else gives it back
        assert_eq!(click(&pl, &mut st, &Part::Search), Some(Press::Shown));
        assert!(st.searching);
        assert_eq!(click(&pl, &mut st, &Part::Tab(1)), Some(Press::Shown));
        assert!(!st.searching && st.tab == 1);
        // pages: the Backstage shows them itself
        assert_eq!(click(&pl, &mut st, &Part::More), Some(Press::Shown));
        assert_eq!(st.page(), "new");
        assert_eq!(click(&pl, &mut st, &Part::Side(2)), Some(Press::Shown));
        assert_eq!(st.page(), "open");
        let (pl, _) = drawn(r, &st, "t.each");
        assert_eq!(click(&pl, &mut st, &Part::Browse), Some(Press::Browse));
        // the places: ล่าสุด is what is shown, เครื่องนี้ asks the program
        assert!(pl.parts.iter().any(|(_, p)| *p == Part::Place(0)) && pl.parts.iter().any(|(_, p)| *p == Part::Place(1)));
        assert_eq!(click(&pl, &mut st, &Part::Place(1)), Some(Press::ThisPc));
        assert_eq!(click(&pl, &mut st, &Part::Place(0)), Some(Press::Shown));
        // the list beside the places: its rows start right of them
        let place = pl.parts.iter().find(|(_, p)| *p == Part::Place(0)).map(|(r, _)| *r).unwrap();
        assert!(pl.parts.iter().filter(|(_, p)| matches!(p, Part::Row(_))).all(|(r, _)| r.x >= place.right()));
        assert_eq!(click(&pl, &mut st, &Part::Side(4)), Some(Press::Shown));
        st.info = vec![("ชื่อ".into(), "รายงาน.docx".into()), ("ขนาด".into(), "12 KB".into())];
        let (pl, p) = drawn(r, &st, "t.each");
        assert_eq!(pl.shown, "info");
        assert!(p.words.iter().any(|w| w == "รายงาน.docx") && p.words.iter().any(|w| w == "ข้อมูล"), "{:?}", p.words);
        // nothing there: eaten, outside: not the Backstage's
        assert_eq!(press(&pl, &parse(WORDS), &mut st, 900, 700), Some(Press::Shown));
        assert_eq!(press(&pl, &parse(WORDS), &mut st, 2000, 10), None);
    }

    #[test]
    fn thousands_of_files_draw_only_the_rows_in_view_and_scroll() {
        let r = Rect::new(0, 0, 1360, 800);
        let mut st = state(5000);
        let (pl, p) = drawn(r, &st, "t.many");
        let rows = pl.parts.iter().filter(|(_, p)| matches!(p, Part::Row(_))).count();
        assert_eq!(rows + pl.groups.len(), pl.fit, "a line is a file or a group's name");
        assert!(rows > 5 && rows < 30, "{rows}");
        assert!(p.words.len() < 200, "only what is in view is written: {}", p.words.len());
        let lines = st.lines().len();
        assert_eq!(pl.count, lines, "the files and their groups' names");
        // the wheel: two rows a notch, never past the end
        let (x, y) = (pl.list.x + 10, pl.list.y + 10);
        assert!(wheel(&pl, &mut st, x, y, 3));
        assert_eq!(st.top, 6);
        assert!(!wheel(&pl, &mut st, 5, 5, 3), "not over the list");
        assert!(wheel(&pl, &mut st, x, y, 100_000));
        assert_eq!(st.top, lines - pl.fit);
        let (pl, _) = drawn(r, &st, "t.many");
        assert!(pl.parts.iter().any(|(_, p)| *p == Part::Row(4999)), "the last row in view");
        assert!(key(Some(&pl), &mut st, crate::EditKey::Home));
        assert_eq!(st.top, 0);
        // typing searches (Thai without its marks), and the list starts again from the top
        for c in "เอกสาร 4999".chars() {
            key(Some(&pl), &mut st, crate::EditKey::Char(c));
        }
        assert_eq!(st.shown(), [4999]);
        assert!(key(Some(&pl), &mut st, crate::EditKey::Backspace));
        assert_eq!(st.search, "เอกสาร 499");
        assert!(!key(Some(&pl), &mut st, crate::EditKey::Enter), "Enter is the program's");
        // what if: a search far too long is kept short
        for _ in 0..1000 {
            key(Some(&pl), &mut st, crate::EditKey::Char('ก'));
        }
        assert_eq!(st.search.chars().count(), SEARCH_MAX);
        // รายการโปรด: the pinned only
        st.search.clear();
        st.tab = 1;
        assert_eq!(st.shown().len(), 500);
    }

    #[test]
    fn a_narrow_or_small_window_keeps_everything_inside() {
        let st = state(30);
        for r in [Rect::new(0, 0, 420, 600), Rect::new(0, 0, 300, 200), Rect::new(0, 0, 60, 40), Rect::new(10, 10, 0, 0)] {
            let (pl, _) = drawn(r, &st, "t.narrow");
            for (pr, part) in &pl.parts {
                assert!(pr.x >= r.x && pr.right() <= r.right() && pr.bottom() <= r.bottom(), "{part:?} at {pr:?} outside {r:?}");
            }
        }
        // narrow: the side bar its icons only, the page still has its list
        let (pl, p) = drawn(Rect::new(0, 0, 420, 600), &st, "t.narrow");
        assert!(pl.side.w < 60);
        assert!(!p.words.iter().any(|w| w == "หน้าแรก"), "icons only");
        assert!(pl.fit > 0);
        assert!(pl.parts.iter().any(|(_, p)| matches!(p, Part::Card(_))));
    }

    #[test]
    fn an_empty_list_says_why() {
        let r = Rect::new(0, 0, 1360, 800);
        let mut st = State::default();
        let (pl, p) = drawn(r, &st, "t.empty");
        assert_eq!(pl.count, 0);
        assert!(p.words.iter().any(|w| w.starts_with("ยังไม่มีไฟล์ที่เปิดล่าสุด")), "{:?}", p.words);
        assert!(!pl.parts.iter().any(|(_, p)| matches!(p, Part::Card(_))), "no templates: no cards");
        st.files = files(3);
        st.search = "ไม่มีแน่".into();
        let (_, p) = drawn(r, &st, "t.empty");
        assert!(p.words.iter().any(|w| w.starts_with("ไม่พบไฟล์ที่ชื่อมี")), "{:?}", p.words);
        // a stale top after the list shrank: the rows still shown
        st.search.clear();
        st.top = 999;
        let (pl, _) = drawn(r, &st, "t.empty");
        assert_eq!(pl.top, 0);
        assert_eq!(pl.parts.iter().filter(|(_, p)| matches!(p, Part::Row(_))).count(), 3);
    }

    #[test]
    fn the_form_opens_it_over_everything_and_closes_it() {
        use crate::{Control, Form, Kind, Live, BOTTOM, LEFT, RIGHT, TOP};
        let c = |kind, id, text, class, bounds| Control { kind, id, text, bounds, anchor: LEFT | TOP | RIGHT | BOTTOM, class, image: "", font_size: 0, bold: false, on_click: "" };
        let controls = [
            c(Kind::Panel, "pages", "", "document", [0, 100, 800, 500]),
            c(Kind::Button, "zoom", "+", "", [700, 560, 40, 30]),
            c(Kind::Label, "status", "", "dim", [0, 570, 600, 30]),
            c(Kind::Panel, "backstage", WORDS, "backstage", [0, 0, 800, 600]),
        ];
        let form = Form { name: "T", title: "", size: [800, 600], controls: &controls };
        let area = Rect::new(0, 0, 800, 600);
        let mut live = Live { focus: Some("pages".into()), ..Live::default() };
        live.hidden.insert("backstage".into());
        live.hidden.insert("status".into());
        live.backstages.insert("backstage".into(), state(500));
        form.open_backstage(&mut live, "backstage");
        assert!(live.backstage_open("backstage"));
        assert!(live.hidden.contains("pages") && live.hidden.contains("zoom"), "what is under it cannot be reached");
        assert!(form.hit(area, &live, 710, 570).is_none() && form.doc_box(area, &live, 400, 300).is_none());
        assert_eq!(live.focus, None);
        // again while open: nothing changes (what it covered is kept)
        form.open_backstage(&mut live, "backstage");
        assert_eq!(live.backstages["backstage"].covered, ["pages", "zoom"]);
        let mut p = Mono::default();
        crate::draw(&mut p, &form, area, &live, None);
        assert!(p.words.iter().any(|w| w == "ค้นหาไฟล์"));
        // the pointer lights its parts, the wheel scrolls its list, keys search
        let pl = placed("T.backstage", area).expect("drawn");
        let row = find_part(&pl, &Part::Row(0));
        assert_eq!(form.hover_keys(area, &live, row.x + 5, row.y + 5), ["T.backstage#bs.r0"]);
        assert!(form.scroll(area, &mut live, row.x + 5, row.y + 5, 1));
        assert_eq!(live.backstages["backstage"].top, 2);
        assert!(form.backstage_key(area, &mut live, crate::EditKey::Char('1')));
        assert_eq!(live.backstages["backstage"].search, "1");
        let search = find_part(&pl, &Part::Search);
        assert_eq!(form.cursor_at(area, &live, search.x + 40, search.y + 5), crate::Cursor::Text);
        // a command is the program's; the back arrow closes it, all as it was
        let save = find_part(&pl, &Part::Side(5));
        assert_eq!(form.press_backstage(area, &mut live, save.x + 5, save.y + 5), Some(Press::Command("save".into())));
        let back = find_part(&pl, &Part::Back);
        assert_eq!(form.press_backstage(area, &mut live, back.x + 5, back.y + 5), Some(Press::Back));
        assert!(!live.backstage_open("backstage"));
        assert!(live.hidden.contains("backstage") && !live.hidden.contains("pages") && !live.hidden.contains("zoom"));
        assert!(live.hidden.contains("status"), "what was hidden before stays hidden");
        assert_eq!(live.focus.as_deref(), Some("pages"));
        assert_eq!(form.press_backstage(area, &mut live, back.x + 5, back.y + 5), None, "closed: clicks are not its");
        assert!(!form.backstage_key(area, &mut live, crate::EditKey::Char('x')));
        // closed twice: nothing breaks
        form.close_backstage(&mut live, "backstage");
        assert!(!live.hidden.contains("pages"));
    }

    #[test]
    fn when_and_where_as_word_says_them() {
        let now = 1_765_000_000; // 2025-12-06 12:46 in Thailand, a Saturday
        assert_eq!(ago(now, now - 10), "เมื่อสักครู่");
        assert_eq!(ago(now, now + 30), "เมื่อสักครู่", "a clock a little off");
        assert_eq!(ago(now, now - 5 * 60), "5 นาทีที่แล้ว");
        assert_eq!(ago(now, now - 10 * 3600), "10 ชม. ที่แล้ว");
        assert_eq!(ago(now, now - 2 * 86_400), "พฤ. 12:46");
        assert_eq!(ago(now, now - 30 * 86_400), "6 พ.ย.");
        assert_eq!(ago(now, now - 400 * 86_400), "1 พ.ย. 2567");
        assert_eq!(ago(now, now + 86_400 * 3), "9 ธ.ค. 2568", "from the future: its day");
        assert!(!ago(i64::MAX, i64::MIN).is_empty(), "never panics");
        let f = RecentFile::new(r"D:\Project.Rust\phai-office\รายงาน.docx");
        assert_eq!(f.name(), "รายงาน.docx");
        if cfg!(windows) {
            assert_eq!(f.folder(), "D: » Project.Rust » phai-office");
        }
        assert_eq!(folder_words(Path::new("/home/rung/เอกสาร")), "home » rung » เอกสาร");
        assert_eq!(RecentFile::new("").name(), "");
        let mut gone = RecentFile::new("/no/such/file/ที่ไม่มี.docx");
        gone.look();
        assert!(gone.gone);
    }

    /// เปิด's list in groups as Word's: ปักหมุด, วันนี้, เมื่อวาน, สัปดาห์นี้, เก่ากว่านั้น by when each was opened
    /// (else changed); a search or รายการโปรด shows no groups; every file still there has an × beside its pin, and
    /// ล้างรายการที่ไม่ได้ปักหมุด lets go of all but the pinned.
    #[test]
    fn the_recent_list_in_groups_by_day_and_cleared() {
        let now = 1_765_000_000; // 2025-12-06 12:46 in Thailand
        let day = 86_400;
        let at = |name: &str, opened: Option<i64>, pinned: bool| RecentFile { path: PathBuf::from(format!("D:/งาน/{name}.docx")), opened, pinned, modified: Some(now - 400 * day), ..RecentFile::default() };
        let mut st = State {
            files: vec![at("เช้านี้", Some(now - 3600), false), at("หมุด", Some(now - 30 * day), true), at("เมื่อวาน", Some(now - day), false), at("สามวัน", Some(now - 3 * day), false), at("ปีก่อน", None, false), at("ห้าโมง", Some(now - 2 * 3600), false)],
            now: Some(now),
            page: "open".into(),
            ..State::default()
        };
        let lines = st.lines();
        let words: Vec<String> = lines.iter().map(|l| match l {
            Line::Group(g) => format!("[{g}]"),
            Line::File(i) => st.files[*i].name().trim_end_matches(".docx").to_string(),
        }).collect();
        assert_eq!(words, ["[ปักหมุด]", "หมุด", "[วันนี้]", "เช้านี้", "ห้าโมง", "[เมื่อวาน]", "เมื่อวาน", "[สัปดาห์นี้]", "สามวัน", "[เก่ากว่านั้น]", "ปีก่อน"]);
        st.search = "วัน".into();
        assert!(st.lines().iter().all(|l| matches!(l, Line::File(_))), "a search: no groups");
        st.search.clear();
        st.tab = 1;
        assert_eq!(st.lines(), [Line::File(1)]);
        st.tab = 0;
        let r = Rect::new(0, 0, 1200, 800);
        let (pl, _) = drawn(r, &st, "groups");
        assert_eq!(pl.groups.iter().map(|g| g.1.as_str()).collect::<Vec<_>>(), ["ปักหมุด", "วันนี้", "เมื่อวาน", "สัปดาห์นี้", "เก่ากว่านั้น"]);
        assert_eq!(pl.count, 11);
        // every row a file of its own: the × beside the pin takes it off the list
        let x = find_part(&pl, &Part::Forget(0));
        assert!(x.right() <= find_part(&pl, &Part::Pin(0)).x);
        assert_eq!(click(&pl, &mut st, &Part::Forget(0)), Some(Press::Forgot(PathBuf::from("D:/งาน/เช้านี้.docx"))));
        assert_eq!(st.files.len(), 5);
        let (pl, _) = drawn(r, &st, "groups");
        assert_eq!(click(&pl, &mut st, &Part::Clear), Some(Press::ClearUnpinned));
        assert_eq!(st.files.iter().map(|f| f.name()).collect::<Vec<_>>(), ["หมุด.docx"]);
        let (pl, _) = drawn(r, &st, "groups");
        assert!(!pl.parts.iter().any(|(_, p)| *p == Part::Clear), "nothing left to clear: no link");
        // what if: thousands of files, a clock before every file, files from tomorrow
        let mut many = State { files: (0..5000).map(|i| at(&format!("ไฟล์ {i}"), Some(now - i * 600), i % 97 == 0)).collect(), now: Some(now), page: "open".into(), ..State::default() };
        let t = std::time::Instant::now();
        assert_eq!(many.lines().len(), 5000 + 5);
        assert!(t.elapsed().as_millis() < 2000);
        many.now = Some(0);
        assert!(many.lines().iter().any(|l| *l == Line::Group("วันนี้".into())), "a file from the future is today's");
        let _ = drawn(Rect::new(0, 0, 300, 200), &many, "many");
    }

    /// สร้าง's chips (Word's): ทั้งหมด and each kind of template, each once in the order they come; one chosen shows
    /// its cards only, a card still the template's own place.
    #[test]
    fn the_new_page_has_a_chip_for_each_kind_of_template() {
        let mut st = State {
            templates: ["เอกสารเปล่า", "หนังสือภายนอก", "จดหมาย", "หนังสือภายใน", "ปฏิทิน"].map(String::from).to_vec(),
            template_kinds: ["", "หนังสือราชการ", "จดหมาย", "หนังสือราชการ", "ปฏิทิน"].map(String::from).to_vec(),
            page: "new".into(),
            ..State::default()
        };
        assert_eq!(st.kinds(), ["หนังสือราชการ", "จดหมาย", "ปฏิทิน"]);
        let r = Rect::new(0, 0, 1200, 800);
        let (pl, _) = drawn(r, &st, "kinds");
        let cards = |pl: &Placed| pl.parts.iter().filter_map(|(_, p)| if let Part::Card(i) = p { Some(*i) } else { None }).collect::<Vec<_>>();
        assert_eq!(cards(&pl), [0, 1, 2, 3, 4]);
        assert_eq!(click(&pl, &mut st, &Part::Kind(1)), Some(Press::Shown));
        let (pl, _) = drawn(r, &st, "kinds");
        assert_eq!(cards(&pl), [1, 3], "หนังสือราชการ only");
        assert_eq!(click(&pl, &mut st, &Part::Card(3)), Some(Press::Template(3)));
        // a narrow window: the chips wrap and stay inside it; a kind past the list shows every card
        let (pl, _) = drawn(Rect::new(0, 0, 420, 800), &st, "kinds");
        assert!(pl.parts.iter().filter(|(_, p)| matches!(p, Part::Kind(_))).all(|(r, _)| r.right() <= 420));
        st.kind = 99;
        assert_eq!(st.templates_shown().len(), 5);
        let _ = drawn(Rect::new(0, 0, 90, 60), &st, "kinds");
    }
}
