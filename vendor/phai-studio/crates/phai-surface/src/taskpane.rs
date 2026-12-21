//! A task pane (a panel of class `taskpane`): the pane Word keeps at the right of its window
//! (ช่วยเหลือ, การนำทาง, สไตล์...) (docs/spec-office.md `TaskPane`). A title row with a close ×, a search
//! box, and under them a list of rows or one page of text (with a back arrow). The panel's words
//! are its first line, `title | hint | empty` (`ช่วยเหลือ | ค้นหาความช่วยเหลือ`), the title, what the empty
//! search box says, and what a list with no rows says (none: ยังไม่มีหัวข้อ).
//!
//! The panel's bounds are the pane's place when it is as wide as the form made it, anchored to the
//! right (`anchor = "top right bottom"`; to the left: `"top left bottom"`); the person may drag its left edge to make it wider or
//! narrower, within [`limits`] (the width is kept in [`State::width`], so it stays while the window
//! lives). Hidden until the program opens it.
//!
//! **An open pane takes its room from what is beside it, as Word's does** ([`crate::Form::layout_live`]):
//! the controls that share its rows are laid out in a window narrower by the pane's width (a document
//! anchored to both sides gets narrower, a scroll bar anchored right moves left); the ribbon above and
//! the status row below are not touched. With none open, the layout is the plain one. A pane
//! anchored left only (`anchor = "top left bottom"`) sits at the left of the window, its edge to drag
//! is its right one, and the others start after it: one property (the anchor), one class. Two panes
//! may be open (left and right); the keyboard is one's, the last opened or clicked. A pane over
//! nothing but itself still keeps what is under it out of reach ([`crate::Form::pane_over`]); a program
//! that draws over its form takes its place from [`crate::Form::rect_live`].
//!
//! What the program gives: [`State`] in [`crate::Live::taskpanes`]: the rows ([`Row`]: id, title,
//! words that are searched too) and, when a row is chosen, the page ([`Page`]: a title and
//! paragraphs; a paragraph starting `• ` is a bullet). Opened by [`crate::Form::open_taskpane`],
//! closed by [`crate::Form::close_taskpane`] or its ×. Clicks: [`crate::Form::press_taskpane`] gives a
//! [`Press`] (a row chosen: the program shows its page by [`State::show`]); the drag of the edge:
//! [`crate::Form::drag_taskpane`] / [`crate::Form::release_taskpane`]; keys while the search box has
//! the keyboard: [`crate::Form::taskpane_key`] (typing filters the rows with [`find`]'s Thai search,
//! ↑ ↓ Home End scroll, Backspace on a page with nothing typed goes back; Escape and Enter are the
//! program's); the wheel: [`crate::Form::scroll`]. Only the rows and lines in view are drawn and
//! placed: a list of thousands costs what a screen of them does, and a page's lines are wrapped once
//! for each width and kept.

use crate::{edit, find, fit, rgba, ribbon, Painter, Rect, Theme};
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// The longest search kept (letters).
const SEARCH_MAX: usize = 100;
/// The most paragraphs, the most letters of one, and the most lines of a page that are laid out
/// (what is beyond is not shown: a page is never longer than a person reads).
const PARAS_MAX: usize = 300;
const PARA_LETTERS: usize = 4_000;
const LINES_MAX: usize = 5_000;
const NO_RESULT: &str = "ไม่พบหัวข้อที่ตรงกับ";
const NO_ROWS: &str = "ยังไม่มีหัวข้อ";

/// What the panel's words say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spec {
    pub title: String,
    pub hint: String,
    /// What the list says when it has no rows (empty: [`NO_ROWS`]'s words).
    pub empty: String,
    /// The pane sits at the left of the window ([`sits_left`]; set by the form, not by the words).
    pub left: bool,
    /// The pane sits at the bottom of the window ([`sits_bottom`]; set by the form): its edge to
    /// drag is its top one, and [`State::width`] is its height.
    pub bottom: bool,
}

/// Reads the panel's words: the first line `title | hint | empty`, anything after it is left out.
pub fn parse(text: &str) -> Spec {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("");
    let mut parts = line.split('|').map(str::trim);
    Spec { title: parts.next().unwrap_or("").into(), hint: parts.next().unwrap_or("").into(), empty: parts.next().unwrap_or("").into(), left: false, bottom: false }
}

/// One row of the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    /// What the program knows it by.
    pub id: String,
    pub title: String,
    /// More words the search finds it by (not shown).
    pub words: String,
    /// How far in the title starts, in steps (a heading's level: 0 is at the edge); the step is
    /// 14 px and never more than a third of the row, so a deep one still shows its words.
    pub indent: u8,
    /// The row is the place the person is at (a heading the caret is under): drawn lit.
    pub current: bool,
    /// An eye button at the row's end (Word's selection pane: what it stands for shown or hidden):
    /// `Some(true)` shown, `Some(false)` hidden (the eye crossed, the title dim); None: no button.
    pub eye: Option<bool>,
    /// A short mark at the row's right end, dim (Word's styles pane: ¶ a paragraph style, a a character's); empty: none.
    pub mark: String,
}

impl Row {
    pub fn new(id: &str, title: &str, words: &str) -> Row {
        Row { id: id.into(), title: title.into(), words: words.into(), ..Row::default() }
    }

    /// The row indented `n` steps.
    pub fn indented(mut self, n: u8) -> Row {
        self.indent = n;
        self
    }

    /// The row with an eye button, `shown` or not.
    pub fn with_eye(mut self, shown: bool) -> Row {
        self.eye = Some(shown);
        self
    }

    /// The row with `mark` at its right end.
    pub fn marked(mut self, mark: &str) -> Row {
        self.mark = mark.into();
        self
    }
}

/// A row held by the pointer to be dragged to another place ([`State::reorder`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Moving {
    /// The row held, by its place in [`State::rows`].
    pub from: usize,
    /// Where the press was, and where the pointer is now (y).
    pub y0: i32,
    pub y: i32,
    /// Moved far enough to be a drag (a third of a row): the place it would go is drawn.
    pub past: bool,
}

/// The longest name typed in place (letters).
const NAME_MAX: usize = 255;

/// A page of text shown in place of the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Page {
    pub title: String,
    pub paragraphs: Vec<String>,
}

/// What the program tells the pane, and what it keeps while open.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub rows: Vec<Row>,
    /// Buttons along the pane's foot, under the list (Word's styles pane: สไตล์ใหม่, ล้างทั้งหมด...): each its id, its
    /// icon ([`ribbon::draw_icon`]) and its words, shown as its tip; a press gives [`Press::Row`] with its id.
    pub foot: Vec<(String, String, String)>,
    /// Tabs under the search box (Word's Navigation pane: หัวเรื่อง หน้า ผลลัพธ์), the one shown `tab`; the program
    /// gives the rows of the tab shown ([`Press::Tab`]). Empty: none.
    pub tabs: Vec<String>,
    pub tab: usize,
    /// The page shown (None: the list).
    pub page: Option<Page>,
    /// What is typed in the search box ([`find`]: Thai without its marks, the wrong keyboard too).
    pub search: String,
    /// The search box has the keyboard (its caret shows).
    pub searching: bool,
    /// A plain list: its rows take you somewhere (a heading's place), they do not open a page, so no
    /// chevron is drawn on them.
    pub plain: bool,
    /// The first row in view, and the first line of the page in view.
    pub top: usize,
    pub page_top: usize,
    /// The width the person dragged it to (None: the form's); a pane at the bottom's height.
    pub width: Option<i32>,
    /// Its left edge is being dragged.
    pub dragging: bool,
    /// Shown ([`crate::Form::open_taskpane`]).
    pub open: bool,
    /// The rows may be dragged to another place (Word's selection pane: the order of what is on
    /// the page); a drag gives [`Press::Moved`] when let go ([`drop_row`]).
    pub reorder: bool,
    /// A row held to be dragged.
    pub moving: Option<Moving>,
    /// A row's title being typed in place (its place in [`State::rows`], the words so far): keys go
    /// to it ([`key`]); Enter keeps it ([`finish_rename`]), Escape lets it go.
    pub renaming: Option<(usize, String)>,
    /// The program answers the search itself (Word's Navigation pane: what is typed is looked for in the
    /// document, its rows the places found, in reading order): every row is shown as given, none sorted
    /// or left out by the search box's words.
    pub own_search: bool,
}

impl State {
    /// The rows the search finds, by their place in [`State::rows`], best first (nothing typed:
    /// all, in order). Grows with the number of rows, never as its square.
    pub fn shown(&self) -> Vec<usize> {
        if self.search.is_empty() || self.own_search {
            return (0..self.rows.len()).collect();
        }
        find::find(&self.search, self.rows.iter().map(|r| [r.title.as_str(), r.words.as_str()]))
    }

    /// Shows a page in place of the list, from its top.
    pub fn show(&mut self, page: Page) {
        self.page = Some(page);
        self.page_top = 0;
    }

    /// Back to the list (the search kept).
    pub fn back(&mut self) {
        self.page = None;
        self.page_top = 0;
    }

    /// Row `i`'s title typed in place from now (F2 or a double-click, as Word renames in its
    /// selection pane): the search box lets the keyboard go. False when there is no such row.
    pub fn rename(&mut self, i: usize) -> bool {
        let Some(row) = self.rows.get(i) else { return false };
        self.renaming = Some((i, row.title.clone()));
        self.searching = false;
        true
    }
}

/// The title typed in place kept: `Press::Renamed(id, words)` for the program (which writes it and
/// gives the rows again); None when nothing was being renamed or the words are empty or the same.
pub fn finish_rename(st: &mut State) -> Option<Press> {
    let (i, name) = st.renaming.take()?;
    let row = st.rows.get_mut(i)?;
    let name = name.trim().to_string();
    if name.is_empty() || name == row.title {
        return None;
    }
    row.title = name.clone();
    Some(Press::Renamed(row.id.clone(), name))
}

/// What a click on the pane asks of the program ([`crate::Form::press_taskpane`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    /// The ×: the pane is closed already.
    Close,
    /// A row, by its id: the program shows its page ([`State::show`]) or does what it means.
    Row(String),
    /// Nothing for the program: the back arrow, the search box given the keyboard, the edge taken
    /// to be dragged. Draw again.
    Shown,
    /// A row's eye button, by the row's id: the program shows or hides what it stands for and gives
    /// the rows again.
    Eye(String),
    /// A row dragged (its id) and let go before the row now at this place in [`State::rows`]
    /// (`rows.len()`: after the last).
    Moved(String, usize),
    /// A row's title typed in place (its id, the new words).
    Renamed(String, String),
    /// A tab chosen ([`State::tabs`], its place): it is shown; the program gives its rows.
    Tab(usize),
}

/// A part of the pane a click or the pointer can be on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// The edge beside the document (the left one of a pane at the right, the right one of a pane at the left), to drag.
    Edge,
    Close,
    Back,
    Search,
    /// A row, by its place in [`State::rows`].
    Row(usize),
    /// A row's eye button, by the row's place in [`State::rows`].
    Eye(usize),
    /// A button of the foot, by its place in [`State::foot`].
    Foot(usize),
    /// A tab, by its place in [`State::tabs`].
    Tab(usize),
}

impl Part {
    /// Its name among the springs (what lights under the pointer).
    pub fn key(&self) -> String {
        match self {
            Part::Edge => "edge".into(),
            Part::Close => "close".into(),
            Part::Back => "back".into(),
            Part::Search => "search".into(),
            Part::Row(i) => format!("r{i}"),
            Part::Eye(i) => format!("e{i}"),
            Part::Foot(i) => format!("f{i}"),
            Part::Tab(i) => format!("tab{i}"),
        }
    }
}

/// One line of a page: a range of a paragraph (the title is paragraph `usize::MAX`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ln {
    pub para: usize,
    pub s: usize,
    pub e: usize,
    /// The first line of a bullet (its • is drawn), and the lines of a bullet (hung under its words).
    pub bullet: bool,
    pub hang: bool,
}

/// A drawn pane: where it was, and each part's place.
#[derive(Debug, Clone, Default)]
pub struct Placed {
    pub r: Rect,
    /// The pane sits at the left of the window (its edge to drag is its right one).
    pub left: bool,
    /// The pane sits at the bottom of the window (its edge to drag is its top one).
    pub bottom: bool,
    pub parts: Vec<(Rect, Part)>,
    /// Where the title is written (x, baseline), shifted right of the back arrow on a page.
    pub title: (i32, i32),
    /// The body: the rows or the lines.
    pub body: Rect,
    /// Rows (or lines) that fit, how many there are, the first shown.
    pub fit: usize,
    pub count: usize,
    pub top: usize,
    /// The page's lines, wrapped for this width.
    pub lines: Option<Rc<Vec<Ln>>>,
}

impl Placed {
    /// The part at (x, y): the smallest that holds it.
    pub fn at(&self, x: i32, y: i32) -> Option<(Rect, Part)> {
        self.parts.iter().filter(|(r, _)| r.contains(x, y)).min_by_key(|(r, _)| r.w as i64 * r.h as i64).cloned()
    }
}

/// A page's wrapped lines and what they are for (its page and width, hashed).
type Kept = (u64, Rc<Vec<Ln>>);

thread_local! {
    /// Where each pane's parts were drawn last, by the panel's key (at most 64 panels).
    static PLACES: RefCell<HashMap<String, Placed>> = RefCell::new(HashMap::new());
    /// A page's wrapped lines, by the panel's key and the page and width they are for (at most 16).
    static WRAPS: RefCell<HashMap<String, Kept>> = RefCell::new(HashMap::new());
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
fn head_words() -> f32 {
    crate::desktop::text(15.0)
}
fn words() -> f32 {
    crate::desktop::text(12.5)
}
fn small() -> f32 {
    crate::desktop::text(11.0)
}
/// A row of the list, and a line of a page.
pub fn row_h() -> i32 {
    u(34)
}
pub fn line_h() -> i32 {
    u(22)
}

/// The baseline of words of `size` in the middle of `r`.
fn base(r: Rect, size: f32) -> i32 {
    r.y + r.h / 2 + (size * 0.36).round() as i32
}

/// The narrowest and the widest the pane may be in a window `area_w` wide: never under 220 (at
/// Windows' size), never over three fifths of the window (and never under the least).
pub fn limits(area_w: i32) -> (i32, i32) {
    let least = u(220);
    (least, (area_w.saturating_mul(3) / 5).max(least))
}

/// Whether a panel anchored `anchor` sits at the left of the window: anchored to the left and not
/// to the right (`anchor = "top left bottom"`). Anchored to the right, to both, or to neither (as
/// every pane was before there was a left): at the right.
pub fn sits_left(anchor: u8) -> bool {
    anchor & crate::LEFT != 0 && anchor & crate::RIGHT == 0 && !sits_bottom(anchor)
}

/// Whether a panel anchored `anchor` sits at the bottom of the window, as Word's horizontal
/// reviewing pane: anchored to the bottom and not to the top (`anchor = "left right bottom"`). It
/// is as wide as the panel (less the panes at its sides) and as high as the person dragged its top
/// edge ([`State::width`], within [`heights`]).
pub fn sits_bottom(anchor: u8) -> bool {
    anchor & crate::BOTTOM != 0 && anchor & crate::TOP == 0
}

/// The lowest and the highest a pane at the bottom may be in a window `area_h` high: never under
/// 120 (at Windows' size), never over three fifths of the window (and never under the least).
pub fn heights(area_h: i32) -> (i32, i32) {
    let least = u(120);
    (least, (area_h.saturating_mul(3) / 5).max(least))
}

/// A pane at the bottom's place: the bottom of the panel `panel`, as high as the person made it
/// within [`heights`], else as the panel is; never above the window's top `area_top` (a window
/// smaller than the least: the pane is what there is).
pub fn bottom_rect(panel: Rect, height: Option<i32>, area_h: i32, area_top: i32) -> Rect {
    let (lo, hi) = heights(area_h);
    let h = height.unwrap_or(panel.h).clamp(lo, hi).min(panel.bottom().saturating_sub(area_top)).max(0);
    Rect::new(panel.x, panel.bottom() - h, panel.w, h)
}

/// The pane's place: at the right end of the panel `panel` (where the form put it; at its left end
/// when `left`: the pane sits at the left of the window), as wide as
/// the person made it ([`State::width`]) within [`limits`], else as the panel is.
pub fn pane_rect(panel: Rect, width: Option<i32>, area_w: i32, left: bool) -> Rect {
    let (lo, hi) = limits(area_w);
    let w = width.unwrap_or(panel.w).clamp(lo, hi);
    if left {
        Rect::new(panel.x, panel.y, w, panel.h)
    } else {
        Rect::new(panel.right() - w, panel.y, w, panel.h)
    }
}

/// Lays the pane out in `r`: every part's place, only the rows or lines in view.
pub fn lay_out(p: &mut dyn Painter, r: Rect, st: &State, key: &str, left: bool, bottom: bool) -> Placed {
    let mut pl = Placed { r, left, bottom, ..Placed::default() };
    if bottom {
        pl.parts.push((Rect::new(r.x, r.y, r.w, u(5).min(r.h)), Part::Edge));
    } else {
        let ew = u(5).min(r.w);
        pl.parts.push((Rect::new(if left { r.right() - ew } else { r.x }, r.y, ew, r.h), Part::Edge));
    }
    let head = Rect::new(r.x, r.y, r.w, u(40));
    let close = Rect::new(r.right() - u(34), r.y + u(6), u(28), u(28));
    if close.x >= r.x && close.bottom() <= r.bottom() {
        pl.parts.push((close, Part::Close));
    }
    let mut tx = r.x + u(14);
    if st.page.is_some() {
        pl.parts.push((Rect::new(r.x + u(8), r.y + u(6), u(28), u(28)), Part::Back));
        tx += u(30);
    }
    pl.title = (tx, base(head, head_words()));
    let search = Rect::new(r.x + u(12), r.y + u(44), (r.w - u(24)).max(0), u(28));
    let mut y = r.y + u(44);
    if search.w >= u(60) && search.bottom() <= r.bottom() {
        pl.parts.push((search, Part::Search));
        y = search.bottom() + u(10);
    }
    // the tabs: a row under the search box, each as wide as its words
    if !st.tabs.is_empty() && st.page.is_none() && y + u(30) <= r.bottom() {
        let mut tx = r.x + u(12);
        for (i, w) in st.tabs.iter().enumerate() {
            let tw = p.width(w, words(), i == st.tab) as i32 + u(20);
            if tx + tw > r.right() - u(8) {
                break;
            }
            pl.parts.push((Rect::new(tx, y, tw, u(30)), Part::Tab(i)));
            tx += tw + u(2);
        }
        y += u(36);
    }
    // the foot's buttons: a row of squares at the bottom, the list above them (none when the pane is too low)
    let foot_h = if !st.foot.is_empty() && st.page.is_none() && r.bottom() - u(44) > y + row_h() { u(40) } else { 0 };
    if foot_h > 0 {
        let s = u(32);
        for i in 0..st.foot.len() {
            let b = Rect::new(r.x + u(10) + i as i32 * (s + u(6)), r.bottom() - u(6) - s, s, s);
            if b.right() <= r.right() - u(6) {
                pl.parts.push((b, Part::Foot(i)));
            }
        }
    }
    let body = Rect::new(r.x + u(8), y, (r.w - u(16)).max(0), (r.bottom() - u(8) - y - foot_h).max(0));
    pl.body = body;
    if body.w < u(60) {
        return pl;
    }
    match &st.page {
        None => {
            let shown = st.shown();
            let fit = (body.h / row_h()).max(0) as usize;
            let top = st.top.min(shown.len().saturating_sub(fit));
            let rw = body.w - if shown.len() > fit { u(10) } else { 0 };
            for (n, &i) in shown.iter().skip(top).take(fit).enumerate() {
                let row = Rect::new(body.x, body.y + n as i32 * row_h(), rw, row_h());
                pl.parts.push((row, Part::Row(i)));
                if st.rows.get(i).is_some_and(|r| r.eye.is_some()) {
                    pl.parts.push((eye_of(row), Part::Eye(i)));
                }
            }
            (pl.fit, pl.count, pl.top) = (fit, shown.len(), top);
        }
        Some(page) => {
            let lines = wrapped(p, key, page, (body.w - u(14)) as f32);
            let fit = (body.h / line_h()).max(0) as usize;
            pl.top = st.page_top.min(lines.len().saturating_sub(fit));
            (pl.fit, pl.count) = (fit, lines.len());
            pl.lines = Some(lines);
        }
    }
    pl
}

/// A row's eye button: a square at its right end.
fn eye_of(row: Rect) -> Rect {
    let s = u(26).min(row.h);
    Rect::new(row.right() - s - u(4), row.y + (row.h - s) / 2, s, s)
}

/// A page's lines for `width` pixels, wrapped once and kept: the title (bold, larger), a blank line
/// between paragraphs. A page changed or a pane resized wraps again; the same page at the same
/// width never does.
fn wrapped(p: &mut dyn Painter, key: &str, page: &Page, width: f32) -> Rc<Vec<Ln>> {
    let mut h = DefaultHasher::new();
    page.hash(&mut h);
    (width as i32, words().to_bits()).hash(&mut h);
    let id = h.finish();
    if let Some(w) = WRAPS.with(|m| m.borrow().get(key).filter(|(i, _)| *i == id).map(|(_, w)| w.clone())) {
        return w;
    }
    let mut out: Vec<Ln> = Vec::new();
    let cut = |s: &str| -> usize { s.char_indices().nth(PARA_LETTERS).map(|(i, _)| i).unwrap_or(s.len()) };
    let title = &page.title[..cut(&page.title)];
    for (s, e) in edit::wrap(p, title, head_words(), width) {
        out.push(Ln { para: usize::MAX, s, e, bullet: false, hang: false });
    }
    out.push(Ln { para: usize::MAX - 1, s: 0, e: 0, bullet: false, hang: false });
    let hang = p.width("•  ", words(), false);
    for (n, para) in page.paragraphs.iter().enumerate().take(PARAS_MAX) {
        if out.len() >= LINES_MAX {
            break;
        }
        let text = &para[..cut(para)];
        let bullet = text.starts_with("• ");
        let from = if bullet { "• ".len() } else { 0 };
        let w = if bullet { width - hang } else { width };
        for (i, (s, e)) in edit::wrap(p, &text[from..], words(), w.max(10.0)).into_iter().enumerate() {
            out.push(Ln { para: n, s: s + from, e: e + from, bullet: bullet && i == 0, hang: bullet });
        }
        // a blank line between paragraphs, but not between the items of a list
        if !(bullet && page.paragraphs.get(n + 1).is_some_and(|p| p.starts_with("• "))) {
            out.push(Ln { para: usize::MAX - 1, s: 0, e: 0, bullet: false, hang: false });
        }
    }
    out.truncate(LINES_MAX);
    let out = Rc::new(out);
    WRAPS.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 16 && !m.contains_key(key) {
            m.clear();
        }
        m.insert(key.to_string(), (id, out.clone()));
    });
    out
}

/// What a click at (x, y) does, from where the pane was drawn last: the back arrow, the search
/// box's keyboard and the edge's drag taken here; what the program must do, given. None: not on it.
pub fn press(placed: &Placed, st: &mut State, x: i32, y: i32) -> Option<Press> {
    if !placed.r.contains(x, y) {
        return None;
    }
    let Some((_, part)) = placed.at(x, y) else {
        st.searching = false;
        return Some(finish_rename(st).unwrap_or(Press::Shown));
    };
    // a press away from the row being renamed keeps what was typed
    if st.renaming.as_ref().is_some_and(|(i, _)| part != Part::Row(*i)) {
        if let Some(done) = finish_rename(st) {
            return Some(done);
        }
    } else if st.renaming.is_some() {
        return Some(Press::Shown);
    }
    if part != Part::Edge {
        // the back arrow keeps the keyboard in the box: a person goes back to search again
        st.searching = matches!(part, Part::Search | Part::Back);
    }
    Some(match part {
        Part::Edge => {
            st.dragging = true;
            Press::Shown
        }
        Part::Close => Press::Close,
        Part::Back => {
            st.back();
            Press::Shown
        }
        Part::Search => Press::Shown,
        Part::Row(i) => {
            let id = st.rows.get(i)?.id.clone();
            if st.reorder {
                // held: a drag takes it to another place ([`move_row`], [`drop_row`])
                st.moving = Some(Moving { from: i, y0: y, y, past: false });
            }
            Press::Row(id)
        }
        Part::Eye(i) => Press::Eye(st.rows.get(i)?.id.clone()),
        Part::Foot(i) => Press::Row(st.foot.get(i)?.0.clone()),
        Part::Tab(i) => {
            if i >= st.tabs.len() {
                return None;
            }
            st.tab = i;
            st.top = 0;
            Press::Tab(i)
        }
    })
}

/// The pointer at `y` while a row is held: past a third of a row it is a drag. True when a row is
/// held (draw again).
pub fn move_row(st: &mut State, y: i32) -> bool {
    let Some(m) = st.moving.as_mut() else { return false };
    m.y = y;
    if (y - m.y0).abs() > row_h() / 3 {
        m.past = true;
    }
    true
}

/// The place among the rows shown a row dragged to `y` would go before (`shown.len()`: after the
/// last), from where the pane was drawn.
fn slot_at(placed: &Placed, y: i32) -> usize {
    let rows = (y - placed.body.y + row_h() / 2).div_euclid(row_h().max(1));
    (placed.top as i64 + rows as i64).clamp(placed.top as i64, (placed.top + placed.fit).min(placed.count) as i64) as usize
}

/// The button let go while a row is held: [`Press::Moved`] when it was dragged to another place
/// (the row before which it goes, by its place in [`State::rows`]); None for a press that did not
/// move it, or a place where it already is.
pub fn drop_row(placed: &Placed, st: &mut State) -> Option<Press> {
    let m = st.moving.take()?;
    if !m.past {
        return None;
    }
    let shown = st.shown();
    let slot = slot_at(placed, m.y);
    let to = shown.get(slot).copied().unwrap_or(st.rows.len());
    if to == m.from || to == m.from + 1 {
        return None;
    }
    Some(Press::Moved(st.rows.get(m.from)?.id.clone(), to))
}

/// The edge dragged to `x`: the width the panel `panel` gives, within [`limits`]. False when it is
/// not being dragged.
pub fn drag(st: &mut State, panel: Rect, x: i32, area_w: i32, left: bool) -> bool {
    if !st.dragging {
        return false;
    }
    let (lo, hi) = limits(area_w);
    st.width = Some(if left { x.saturating_sub(panel.x) } else { panel.right().saturating_sub(x) }.clamp(lo, hi));
    true
}

/// A pane at the bottom's top edge dragged to `y`: the height the panel `panel` gives, within
/// [`heights`]. False when it is not being dragged.
pub fn drag_bottom(st: &mut State, panel: Rect, y: i32, area_h: i32) -> bool {
    if !st.dragging {
        return false;
    }
    let (lo, hi) = heights(area_h);
    st.width = Some(panel.bottom().saturating_sub(y).clamp(lo, hi));
    true
}

/// The wheel over the pane: `lines` notches (down when positive), three rows or lines a notch.
/// True when it was over the pane.
pub fn wheel(placed: &Placed, st: &mut State, x: i32, y: i32, lines: i32) -> bool {
    if !placed.r.contains(x, y) {
        return false;
    }
    scroll(placed, st, lines.saturating_mul(3));
    true
}

fn scroll(placed: &Placed, st: &mut State, by: i32) {
    let most = placed.count.saturating_sub(placed.fit) as i64;
    let now = if st.page.is_some() { st.page_top } else { st.top };
    let to = (now as i64 + by as i64).clamp(0, most) as usize;
    if st.page.is_some() {
        st.page_top = to;
    } else {
        st.top = to;
    }
}

/// A key while the search box has the keyboard: letters search (a page goes back to the list),
/// Backspace takes one back (none left on a page: back), ↑ ↓ Home End scroll. False: not the
/// pane's (the box has not the keyboard; Escape, Enter).
pub fn key(placed: Option<&Placed>, st: &mut State, k: crate::EditKey) -> bool {
    use crate::EditKey as K;
    if let Some((_, name)) = st.renaming.as_mut() {
        // a title typed in place: letters, Backspace; Enter and Escape are the program's
        return match k {
            K::Char(c) if !c.is_control() => {
                if name.chars().count() < NAME_MAX {
                    name.push(c);
                }
                true
            }
            K::Backspace => {
                name.pop();
                true
            }
            _ => false,
        };
    }
    if !st.searching {
        return false;
    }
    match k {
        K::Char(c) if !c.is_control() => {
            if st.search.chars().count() < SEARCH_MAX {
                st.search.push(c);
            }
            st.back();
            st.top = 0;
            true
        }
        K::Backspace => {
            if st.search.pop().is_some() {
                st.top = 0;
            } else if st.page.is_some() {
                st.back();
            }
            true
        }
        K::Up | K::Down | K::Home | K::End => {
            let Some(pl) = placed else { return false };
            let by = match k {
                K::Up => -1,
                K::Down => 1,
                K::Home => i32::MIN / 2,
                _ => i32::MAX / 2,
            };
            scroll(pl, st, by);
            true
        }
        _ => false,
    }
}

/// Draws the pane in `r`; `lit(part key)` how lit each part is under the pointer. Remembers where
/// every part went, under `key`, for [`placed`].
pub fn draw(p: &mut dyn Painter, r: Rect, spec: &Spec, st: Option<&State>, t: &Theme, key: &str, lit: &dyn Fn(&str) -> f32) {
    let empty = State::default();
    let st = st.unwrap_or(&empty);
    let (left, bottom) = (spec.left, spec.bottom);
    let pl = lay_out(p, r, st, key, left, bottom);
    p.clip(Some(r));
    let line = if t.glass { crate::look::rim(46) } else { t.lit(90) };
    if t.glass {
        p.fill(r, rgba(5, 20, 14, 250));
    } else {
        p.fill(r, Theme::solid(t.window));
    }
    let rim = if t.glass { crate::look::rim(70) } else { t.lit(110) };
    // the edge lights when the pointer is on it or it is dragged
    let e = lit("edge");
    let glow = (e > 0.01 || st.dragging).then(|| rgba(t.accent.0, t.accent.1, t.accent.2, if st.dragging { 200 } else { (150.0 * e.min(1.0)) as u8 }));
    if bottom {
        p.fill(Rect::new(r.x, r.y, r.w, 1), rim);
        if let Some(g) = glow {
            p.fill(Rect::new(r.x, r.y, r.w, u(3).min(r.h)), g);
        }
    } else {
        let rim_x = if left { r.right() - 1 } else { r.x };
        p.fill(Rect::new(rim_x, r.y, 1, r.h), rim);
        if let Some(g) = glow {
            p.fill(Rect::new(if left { r.right() - u(3) } else { r.x }, r.y, u(3), r.h), g);
        }
    }
    // the title: the spec's, or the page's when one is shown
    let (tx, ty) = pl.title;
    let close_x = pl.parts.iter().find(|(_, q)| *q == Part::Close).map(|(c, _)| c.x).unwrap_or(r.right());
    let title = fit(p, &spec.title, head_words(), true, (close_x - tx - u(8)).max(0) as f32);
    p.text(&title, head_words(), tx, ty, t.text, true);
    for (pr, part) in &pl.parts {
        let k = lit(&part.key());
        match part {
            Part::Edge => {}
            Part::Eye(i) => {
                let shown = st.rows.get(*i).and_then(|r| r.eye).unwrap_or(true);
                if k > 0.01 {
                    p.round(*pr, 5.0, &mut |_, _, _| t.lit((40.0 * k.min(1.2)) as u8));
                }
                p.icon(if shown { "eye-16" } else { "eye-off-16" }, pr.x + (pr.w - 16) / 2, pr.y + (pr.h - 16) / 2, if shown { t.text } else { t.dim });
            }
            Part::Close => {
                if k > 0.01 {
                    p.round(*pr, 5.0, &mut |_, _, _| t.lit((44.0 * k.min(1.2)) as u8));
                }
                crate::backstage::cross(p, *pr, Theme::solid(if k > 0.01 { t.text } else { t.dim }));
            }
            Part::Tab(i) => {
                let Some(w) = st.tabs.get(*i) else { continue };
                let on = *i == st.tab;
                if k > 0.01 && !on {
                    p.round(*pr, 5.0, &mut |_, _, _| t.lit((30.0 * k.min(1.2)) as u8));
                }
                p.text(w, words(), pr.x + u(10), base(*pr, words()), if on { t.text } else { t.dim }, on);
                if on {
                    // the tab shown: the accent's line under its words (Word's)
                    p.fill(Rect::new(pr.x + u(8), pr.bottom() - u(3), pr.w - u(16), u(2)), Theme::solid(t.accent));
                }
            }
            Part::Foot(i) => {
                let Some((_, icon, _)) = st.foot.get(*i) else { continue };
                if k > 0.01 {
                    p.round(*pr, 5.0, &mut |_, _, _| t.lit((40.0 * k.min(1.2)) as u8));
                }
                ribbon::draw_icon(p, icon, pr.x + (pr.w - u(20)) / 2, pr.y + (pr.h - u(20)) / 2, u(20), t.text, false);
            }
            Part::Back => {
                if k > 0.01 {
                    p.round(*pr, pr.h as f32 / 2.0, &mut |_, _, _| t.lit((40.0 * k.min(1.2)) as u8));
                }
                ribbon::draw_icon(p, "go-back", pr.x + (pr.w - u(20)) / 2, pr.y + (pr.h - u(20)) / 2, u(20), t.text, false);
            }
            Part::Search => {
                let (fr, fg, fb) = t.field;
                let rim = if st.searching { Theme::solid(t.accent) } else if k > 0.01 { rgba(t.accent.0, t.accent.1, t.accent.2, 160) } else { rgba(t.rim.0, t.rim.1, t.rim.2, 90) };
                let fill = rgba(fr, fg, fb, t.field_a.max(140));
                p.round(*pr, 6.0, &mut |_, _, d| if d > -1.1 { rim } else { fill });
                ribbon::draw_icon(p, "find", pr.x + u(8), pr.y + (pr.h - u(16)) / 2, u(16), t.text, false);
                let x = pr.x + u(30);
                let room = (pr.right() - x - u(8)) as f32;
                let caret = |p: &mut dyn Painter, cx: i32| {
                    if st.searching {
                        p.fill(Rect::new(cx, pr.y + u(6), 1, pr.h - u(12)), Theme::solid(t.accent));
                    }
                };
                if st.search.is_empty() {
                    let s = fit(p, &spec.hint, words(), false, room);
                    p.text(&s, words(), x, base(*pr, words()), t.dim, false);
                    caret(p, x);
                } else {
                    let s = crate::backstage::tail(p, &st.search, words(), room - 4.0);
                    let w = p.text(&s, words(), x, base(*pr, words()), t.text, false) as i32;
                    caret(p, x + w + 1);
                }
            }
            Part::Row(i) => {
                let Some(row) = st.rows.get(*i) else { continue };
                if k > 0.01 {
                    p.round(*pr, 6.0, &mut |_, _, _| t.lit((30.0 * k.min(1.2)) as u8));
                }
                if row.current {
                    p.round(*pr, 6.0, &mut |_, _, _| t.lit(34));
                    p.fill(Rect::new(pr.x, pr.y + u(6), u(3), (pr.h - u(12)).max(1)), Theme::solid(t.accent));
                }
                if st.moving.is_some_and(|m| m.past && m.from == *i) {
                    // the row being dragged: lit where it was
                    p.round(*pr, 6.0, &mut |_, _, _| t.lit(26));
                }
                let step = (row.indent as i32 * u(14)).min((pr.w - u(26)).max(0) / 3);
                let mark_w = if row.mark.is_empty() { 0 } else { p.width(&row.mark, small(), false) as i32 + u(10) };
                let eye = if row.eye.is_some() { u(30) } else { 0 } + mark_w;
                if mark_w > 0 {
                    // the mark at the right end, before the chevron, dim
                    let mx = pr.right() - u(22) - mark_w + u(4);
                    p.text(&row.mark, small(), mx, base(*pr, small()), t.dim, false);
                }
                let tx = pr.x + u(10) + step;
                match st.renaming.as_ref().filter(|(k, _)| k == i) {
                    Some((_, name)) => {
                        // typed in place: a field with the words so far and the caret at their end
                        let f = Rect::new(tx - u(4), pr.y + u(4), (pr.right() - eye - u(6) - (tx - u(4))).max(u(20)), pr.h - u(8));
                        let (fr, fg, fb) = t.field;
                        let (rim, fill) = (Theme::solid(t.accent), rgba(fr, fg, fb, t.field_a.max(200)));
                        p.round(f, 4.0, &mut |_, _, d| if d > -1.1 { rim } else { fill });
                        let s = crate::backstage::tail(p, name, words(), (f.w - u(10)) as f32);
                        let w = p.text(&s, words(), tx, base(*pr, words()), t.text, false) as i32;
                        p.fill(Rect::new(tx + w + 1, f.y + u(4), 1, (f.h - u(8)).max(1)), Theme::solid(t.accent));
                    }
                    None => {
                        let s = fit(p, &row.title, words(), false, (pr.w - u(26) - step - eye) as f32);
                        p.text(&s, words(), tx, base(*pr, words()), if row.eye == Some(false) { t.dim } else { t.text }, row.current);
                    }
                }
                // a chevron: the row opens a page (not on a plain list, where a row only goes somewhere)
                if !st.plain && row.eye.is_none() {
                    let (cx, cy) = (pr.right() - u(12), pr.y + pr.h / 2);
                    for d in 0..u(4) {
                        p.fill(Rect::new(cx - d, cy - d, 2, 2), Theme::solid(t.dim));
                        p.fill(Rect::new(cx - d, cy + d, 2, 2), Theme::solid(t.dim));
                    }
                }
            }
        }
    }
    let b = pl.body;
    match (&st.page, &pl.lines) {
        (Some(page), Some(lines)) if b.w > 0 => {
            for (n, ln) in lines.iter().skip(pl.top).take(pl.fit).enumerate() {
                let by = b.y + n as i32 * line_h();
                let row = Rect::new(b.x, by, b.w, line_h());
                match ln.para {
                    usize::MAX => {
                        let s = &page.title[ln.s..ln.e];
                        p.text(s, head_words(), b.x + u(6), base(row, head_words()), t.text, true);
                    }
                    n if n < usize::MAX - 1 => {
                        let Some(para) = page.paragraphs.get(n) else { continue };
                        let x = b.x + u(6) + if ln.hang { (p.width("•  ", words(), false)) as i32 } else { 0 };
                        if ln.bullet {
                            p.text("•", words(), b.x + u(6), base(row, words()), t.dim, false);
                        }
                        p.text(&para[ln.s..ln.e], words(), x, base(row, words()), t.text, false);
                    }
                    _ => {}
                }
            }
        }
        (None, _) if b.w > 0 && pl.count == 0 && b.h >= u(30) => {
            // a pane that answers its own search found nothing: that is said, not that it has no rows
            let none_found = st.own_search && !st.search.is_empty();
            let say = if st.rows.is_empty() && !none_found { if spec.empty.is_empty() { NO_ROWS.to_string() } else { spec.empty.clone() } } else { format!("{NO_RESULT} «{}»", st.search) };
            let s = fit(p, &say, small(), false, (b.w - u(16)) as f32);
            p.text(&s, small(), b.x + u(8), b.y + u(20), t.dim, false);
        }
        _ => {}
    }
    // a row dragged: an accent line where it would go
    if let Some(m) = st.moving.filter(|m| m.past && st.page.is_none()) {
        let slot = slot_at(&pl, m.y);
        let ly = b.y + (slot - pl.top) as i32 * row_h();
        p.fill(Rect::new(b.x + u(4), ly - 1, (b.w - u(8)).max(1), 2), Theme::solid(t.accent));
    }
    // the scroll bar: where what is in view is among it all
    if pl.count > pl.fit && pl.fit > 0 && b.h > 0 {
        let track = Rect::new(b.right() - u(5), b.y, u(4), b.h);
        p.round(track, 2.0, &mut |_, _, _| t.lit(22));
        let th = ((b.h as i64 * pl.fit as i64 / pl.count as i64) as i32).max(u(20)).min(b.h);
        let most = (pl.count - pl.fit) as i64;
        let ty = b.y + ((b.h - th) as i64 * pl.top as i64 / most.max(1)) as i32;
        p.round(Rect::new(track.x, ty, track.w, th), 2.0, &mut |_, _, _| t.lit(90));
    }
    p.fill(Rect::new(r.x + u(12), r.y + u(40), (r.w - u(24)).max(0), 1), line);
    p.clip(None);
    remember(key, pl);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EditKey;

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

    const WORDS: &str = "ช่วยเหลือ | ค้นหาความช่วยเหลือ";

    fn spec() -> Spec {
        parse(WORDS)
    }

    fn state(n: usize) -> State {
        let rows = (0..n).map(|i| Row::new(&format!("t{i}"), &format!("หัวข้อที่ {i}"), if i == 2 { "ตัวหนา bold" } else { "" })).collect();
        State { rows, open: true, ..State::default() }
    }

    fn drawn(r: Rect, st: &State, key: &str) -> (Placed, Mono) {
        let mut p = Mono::default();
        draw(&mut p, r, &spec(), Some(st), &Theme::default(), key, &|_| 0.0);
        (placed(key, r).expect("remembered"), p)
    }

    fn find_part(pl: &Placed, part: &Part) -> Rect {
        pl.parts.iter().find(|(_, p)| p == part).map(|(r, _)| *r).unwrap_or_else(|| panic!("{part:?} not placed"))
    }

    fn click(pl: &Placed, st: &mut State, part: &Part) -> Option<Press> {
        let r = find_part(pl, part);
        press(pl, st, r.x + r.w / 2, r.y + r.h / 2)
    }

    fn page(paras: usize) -> Page {
        Page { title: "ตัวหนา".into(), paragraphs: (0..paras).map(|i| format!("ย่อหน้าที่ {i} มีคำไทยและ English words ที่ยาวพอจะขึ้นบรรทัดใหม่ในบานข้าง")).collect() }
    }

    const R: Rect = Rect { x: 1000, y: 106, w: 320, h: 600 };

    #[test]
    fn the_words_say_the_title_and_the_hint() {
        assert_eq!(spec(), Spec { title: "ช่วยเหลือ".into(), hint: "ค้นหาความช่วยเหลือ".into(), empty: String::new(), left: false, bottom: false });
        assert_eq!(parse("# note\n\n  สไตล์  \nอีกบรรทัด"), Spec { title: "สไตล์".into(), hint: String::new(), empty: String::new(), left: false, bottom: false });
        assert_eq!(parse("การเลือก | ค้นหา | ไม่มีรูปบนหน้า ").empty, "ไม่มีรูปบนหน้า");
        // a list with no rows says the panel's own words, else the pane's
        for (words, says) in [("การเลือก | ค้นหา | ไม่มีรูปบนหน้า", "ไม่มีรูปบนหน้า"), ("การเลือก | ค้นหา", NO_ROWS)] {
            let mut p = Mono::default();
            draw(&mut p, R, &parse(words), Some(&State { open: true, ..State::default() }), &Theme::default(), "t.empty", &|_| 0.0);
            assert!(p.words.iter().any(|w| w == says), "{says}: {:?}", p.words);
        }
        assert_eq!(parse(""), Spec::default());
    }

    #[test]
    fn the_title_the_close_the_search_box_and_the_rows_are_drawn() {
        let (pl, p) = drawn(R, &state(5), "t.pane");
        assert!(p.words.contains(&"ช่วยเหลือ".to_string()));
        assert!(p.words.contains(&"ค้นหาความช่วยเหลือ".to_string()), "the hint of the empty search box");
        assert!(p.words.contains(&"หัวข้อที่ 3".to_string()));
        for part in [Part::Edge, Part::Close, Part::Search, Part::Row(0), Part::Row(4)] {
            assert!(find_part(&pl, &part).w > 0);
        }
        assert!(pl.parts.iter().all(|(r, _)| r.x >= R.x && r.right() <= R.right() && r.bottom() <= R.bottom()), "every part inside the pane");
        assert!(!pl.parts.iter().any(|(_, p)| *p == Part::Back), "no back arrow on the list");
    }

    /// Tabs under the search box: the list starts under them, a press shows the tab and gives it to the program.
    #[test]
    fn tabs_under_the_search_box() {
        let mut st = state(40);
        st.tabs = vec!["หัวเรื่อง".into(), "หน้า".into(), "ผลลัพธ์".into()];
        st.top = 5;
        let (pl, p) = drawn(R, &st, "t.pane");
        let tabs: Vec<Rect> = pl.parts.iter().filter(|(_, pt)| matches!(pt, Part::Tab(_))).map(|(r, _)| *r).collect();
        assert_eq!(tabs.len(), 3);
        assert!(pl.parts.iter().filter(|(_, pt)| matches!(pt, Part::Row(_))).all(|(r, _)| r.y >= tabs[0].bottom()), "the rows under the tabs");
        assert!(p.words.contains(&"ผลลัพธ์".to_string()));
        assert_eq!(click(&pl, &mut st, &Part::Tab(2)), Some(Press::Tab(2)));
        assert_eq!((st.tab, st.top), (2, 0), "shown from its first row");
    }

    /// The foot's buttons sit under the list, which stops above them, and a press gives their id; a row's mark is drawn.
    #[test]
    fn the_foot_s_buttons_and_a_row_s_mark() {
        let mut st = state(60);
        st.foot = vec![("do:new".into(), "style-new".into(), "สไตล์ใหม่".into()), ("do:clear".into(), "clear-format".into(), "ล้างทั้งหมด".into())];
        st.rows[0] = Row::new("t0", "ปกติ", "").marked("¶");
        let (pl, p) = drawn(R, &st, "t.pane");
        let foot: Vec<Rect> = pl.parts.iter().filter(|(_, pt)| matches!(pt, Part::Foot(_))).map(|(r, _)| *r).collect();
        assert_eq!(foot.len(), 2);
        assert!(pl.parts.iter().filter(|(_, pt)| matches!(pt, Part::Row(_))).all(|(r, _)| r.bottom() <= foot[0].y), "the rows stop above the foot");
        assert_eq!(click(&pl, &mut st, &Part::Foot(1)), Some(Press::Row("do:clear".into())));
        assert!(p.words.contains(&"¶".to_string()), "{:?}", p.words);
    }

    #[test]
    fn a_click_on_a_row_asks_the_program_and_the_close_closes() {
        let mut st = state(5);
        let (pl, _) = drawn(R, &st, "t.pane");
        assert_eq!(click(&pl, &mut st, &Part::Row(3)), Some(Press::Row("t3".into())));
        assert_eq!(click(&pl, &mut st, &Part::Close), Some(Press::Close));
        // the search box takes the keyboard; a click on nothing gives it back
        assert_eq!(click(&pl, &mut st, &Part::Search), Some(Press::Shown));
        assert!(st.searching);
        assert_eq!(press(&pl, &mut st, R.x + 30, R.bottom() - 2), Some(Press::Shown));
        assert!(!st.searching);
        // a click outside the pane is not the pane's
        assert_eq!(press(&pl, &mut st, R.x - 5, R.y + 100), None);
    }

    #[test]
    fn typing_filters_the_rows_with_the_thai_search_and_backspace_widens() {
        let mut st = state(30);
        let (pl, _) = drawn(R, &st, "t.pane");
        click(&pl, &mut st, &Part::Search);
        // not searching: keys are the program's
        let mut other = state(3);
        assert!(!key(Some(&pl), &mut other, EditKey::Char('a')));
        // "หัวข้อที่ 2" has 2 in its title; the hidden words of row 2 find "bold"
        for c in "bold".chars() {
            assert!(key(Some(&pl), &mut st, EditKey::Char(c)));
        }
        assert_eq!(st.shown(), vec![2], "the words that are not shown are searched too");
        let (pl, p) = drawn(R, &st, "t.pane");
        assert_eq!(pl.count, 1);
        assert!(p.words.contains(&"หัวข้อที่ 2".to_string()) && !p.words.contains(&"หัวข้อที่ 3".to_string()));
        // the wrong keyboard: ตัวหนา typed on the English keys
        st.search = "wzj".into();
        assert!(st.shown().is_empty() || st.shown().len() < 30);
        // nothing found: it says so
        st.search = "zzzzqq".into();
        let (pl, p) = drawn(R, &st, "t.pane");
        assert_eq!(pl.count, 0);
        assert!(p.words.iter().any(|w| w.starts_with(NO_RESULT)));
        for _ in 0..6 {
            key(Some(&pl), &mut st, EditKey::Backspace);
        }
        assert_eq!(st.shown().len(), 30);
        // a long search is cut, not kept without end
        for _ in 0..500 {
            key(Some(&pl), &mut st, EditKey::Char('ก'));
        }
        assert_eq!(st.search.chars().count(), SEARCH_MAX);
    }

    #[test]
    fn a_page_wraps_scrolls_and_back_returns() {
        let mut st = state(5);
        st.show(page(40));
        let (pl, p) = drawn(R, &st, "t.pane");
        assert!(pl.parts.iter().any(|(_, p)| *p == Part::Back));
        assert!(!pl.parts.iter().any(|(_, p)| matches!(p, Part::Row(_))), "the list is not shown with a page");
        assert!(pl.count > pl.fit, "forty paragraphs do not fit");
        assert!(p.words.contains(&"ตัวหนา".to_string()));
        // each line fits the width
        assert!(p.words.iter().all(|w| w.chars().count() as f32 * 7.0 <= (R.w - u(16)) as f32 + 1.0));
        // the keys scroll; End shows the last line, Home the first
        st.searching = true;
        assert!(key(Some(&pl), &mut st, EditKey::End));
        let (pl, _) = drawn(R, &st, "t.pane");
        assert_eq!(pl.top, pl.count - pl.fit);
        assert!(key(Some(&pl), &mut st, EditKey::Home));
        assert_eq!(st.page_top, 0);
        // the wheel: three lines a notch, never past the end
        assert!(wheel(&pl, &mut st, R.x + 50, R.y + 200, 2));
        assert_eq!(st.page_top, 6);
        assert!(wheel(&pl, &mut st, R.x + 50, R.y + 200, 100_000));
        let (pl, _) = drawn(R, &st, "t.pane");
        assert_eq!(pl.top, pl.count - pl.fit);
        assert!(!wheel(&pl, &mut st, R.x - 10, R.y + 200, 1), "off the pane");
        // the back arrow: the list again, from its top
        assert_eq!(click(&pl, &mut st, &Part::Back), Some(Press::Shown));
        assert!(st.page.is_none() && st.page_top == 0);
    }

    #[test]
    fn typing_on_a_page_goes_back_to_the_list_and_backspace_goes_back() {
        let mut st = state(5);
        st.show(page(3));
        st.searching = true;
        assert!(key(None, &mut st, EditKey::Backspace));
        assert!(st.page.is_none(), "nothing typed: Backspace goes back");
        st.show(page(3));
        assert!(key(None, &mut st, EditKey::Char('ห')));
        assert!(st.page.is_none() && st.search == "ห", "typing searches the list");
        // Escape and Enter are the program's
        assert!(!key(None, &mut st, EditKey::Enter));
    }

    #[test]
    fn only_the_rows_in_view_are_placed_however_many_there_are() {
        let st = state(100_000);
        let t0 = std::time::Instant::now();
        let (pl, p) = drawn(R, &st, "t.pane");
        assert!(pl.parts.len() < 40, "{} parts", pl.parts.len());
        assert_eq!(pl.count, 100_000);
        assert!(p.words.len() < 40);
        assert!(t0.elapsed().as_millis() < 2000, "{:?}", t0.elapsed());
        // the wheel and End reach the last row, never beyond
        let mut st = st;
        st.searching = true;
        key(Some(&pl), &mut st, EditKey::End);
        let (pl, _) = drawn(R, &st, "t.pane");
        assert_eq!(pl.top + pl.fit, 100_000);
        assert!(matches!(pl.parts.iter().filter_map(|(_, p)| if let Part::Row(i) = p { Some(*i) } else { None }).max(), Some(99_999)));
    }

    #[test]
    fn a_huge_page_is_cut_and_wrapped_once_for_each_width() {
        let mut st = state(1);
        st.show(Page { title: "ยาว".repeat(5000), paragraphs: (0..2000).map(|_| "ก".repeat(30_000)).collect() });
        let t0 = std::time::Instant::now();
        let (pl, _) = drawn(R, &st, "t.big");
        assert!(pl.count <= LINES_MAX);
        let first = t0.elapsed();
        // the same page at the same width is not wrapped again
        let t1 = std::time::Instant::now();
        let (again, _) = drawn(R, &st, "t.big");
        assert!(Rc::ptr_eq(pl.lines.as_ref().unwrap(), again.lines.as_ref().unwrap()));
        assert!(t1.elapsed() <= first, "{:?} vs {first:?}", t1.elapsed());
        // another width wraps again
        let narrow = Rect::new(R.x + 40, R.y, R.w - 40, R.h);
        let (n, _) = drawn(narrow, &st, "t.big");
        assert!(!Rc::ptr_eq(pl.lines.as_ref().unwrap(), n.lines.as_ref().unwrap()));
        // an empty page, and a page of nothing
        st.show(Page::default());
        let (e, _) = drawn(R, &st, "t.big");
        assert!(e.count >= 1);
    }

    #[test]
    fn bullets_hang_their_lines_under_the_words() {
        let mut st = state(1);
        st.show(Page { title: "ปุ่มลัด".into(), paragraphs: vec!["• ".to_string() + &"คำ ".repeat(60), "ปกติ".into()] });
        let (pl, _) = drawn(R, &st, "t.pane");
        let lines = pl.lines.unwrap();
        let bullets: Vec<&Ln> = lines.iter().filter(|l| l.para == 0).collect();
        assert!(bullets.len() > 2, "long: several lines");
        assert!(bullets[0].bullet && bullets.iter().skip(1).all(|l| !l.bullet && l.hang));
        assert!(lines.iter().filter(|l| l.para == 1).all(|l| !l.hang));
    }

    /// Where each row's words start, and whether bold: indented rows (a heading's level) start further
    /// in, never more than a third of the row; the current row is bold; a plain list has no chevrons.
    #[test]
    fn rows_are_indented_by_level_and_the_current_one_is_bold() {
        #[derive(Default)]
        struct Rec {
            at: Vec<(String, i32, bool)>,
            marks: usize,
        }
        impl Painter for Rec {
            fn fill(&mut self, r: Rect, _: u32) {
                if r.w == 2 && r.h == 2 {
                    self.marks += 1;
                }
            }
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.at.push((s.to_string(), x, b));
                s.chars().count() as f32 * 7.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let mut st = State { rows: vec![Row::new("a", "หนึ่ง", ""), Row::new("b", "สอง", "").indented(1), Row::new("c", "สาม", "").indented(3), Row::new("d", "สี่", "").indented(255)], open: true, ..State::default() };
        st.rows[1].current = true;
        let mut p = Rec::default();
        draw(&mut p, R, &spec(), Some(&st), &Theme::default(), "t.indent", &|_| 0.0);
        let x_of = |p: &Rec, w: &str| p.at.iter().find(|(s, _, _)| s == w).map(|(_, x, b)| (*x, *b)).unwrap();
        let (x0, b0) = x_of(&p, "หนึ่ง");
        assert_eq!(x_of(&p, "สอง"), (x0 + u(14), true));
        assert!(!b0);
        assert_eq!(x_of(&p, "สาม").0, x0 + 3 * u(14));
        assert!(x_of(&p, "สี่").0 - x0 <= (R.w - u(16) - u(26)) / 3, "never more than a third of the row");
        let with = p.marks;
        st.plain = true;
        let mut q = Rec::default();
        draw(&mut q, R, &spec(), Some(&st), &Theme::default(), "t.indent2", &|_| 0.0);
        assert!(q.marks < with, "no chevrons on a plain list ({} < {with})", q.marks);
        assert_eq!(with - q.marks, 4 * 2 * u(4) as usize, "two dots a step, four rows");
    }

    #[test]
    fn a_pane_at_the_left_has_its_edge_at_the_right_and_drags_from_there() {
        use crate::{BOTTOM, LEFT, RIGHT, TOP};
        assert!(sits_left(LEFT | TOP | BOTTOM) && !sits_left(RIGHT | TOP | BOTTOM) && !sits_left(LEFT | RIGHT) && !sits_left(0));
        let panel = Rect::new(0, R.y, 300, R.h);
        let mut st = state(3);
        assert_eq!(pane_rect(panel, None, 1360, true), panel);
        let mut p = Mono::default();
        draw(&mut p, panel, &Spec { left: true, ..spec() }, Some(&st), &Theme::default(), "t.left", &|_| 0.0);
        let pl = placed("t.left", panel).expect("remembered");
        assert!(pl.left);
        let e = find_part(&pl, &Part::Edge);
        assert_eq!(e.right(), panel.right(), "the edge is the right one");
        assert!(pl.parts.iter().all(|(r, _)| r.x >= panel.x && r.right() <= panel.right()), "every part inside the pane");
        assert_eq!(press(&pl, &mut st, e.x + 1, e.y + 50), Some(Press::Shown));
        assert!(st.dragging);
        assert!(drag(&mut st, panel, 400, 1360, true));
        assert_eq!(st.width, Some(400));
        assert_eq!(pane_rect(panel, st.width, 1360, true), Rect::new(0, panel.y, 400, panel.h));
        drag(&mut st, panel, -5000, 1360, true);
        assert_eq!(st.width, Some(limits(1360).0));
        drag(&mut st, panel, 5000, 1360, true);
        assert_eq!(st.width, Some(1360 * 3 / 5));
    }

    #[test]
    fn the_edge_is_dragged_within_the_limits_and_kept() {
        let panel = R;
        let mut st = state(3);
        assert!(!drag(&mut st, panel, 800, 1360, false), "not taken yet");
        let (pl, _) = drawn(R, &st, "t.pane");
        let e = find_part(&pl, &Part::Edge);
        assert_eq!(press(&pl, &mut st, e.x + 1, e.y + 50), Some(Press::Shown));
        assert!(st.dragging);
        // 100 px to the left: wider by 100
        assert!(drag(&mut st, panel, R.x - 100, 1360, false));
        assert_eq!(st.width, Some(R.w + 100));
        assert_eq!(pane_rect(panel, st.width, 1360, false), Rect::new(panel.right() - 420, panel.y, 420, panel.h));
        // what if: dragged far left (not past three fifths of the window), far right (not under the least)
        drag(&mut st, panel, -5000, 1360, false);
        assert_eq!(st.width, Some(1360 * 3 / 5));
        drag(&mut st, panel, 5000, 1360, false);
        assert_eq!(st.width, Some(limits(1360).0));
        // a tiny window: the least wins over three fifths
        assert_eq!(limits(100), (u(220), u(220)));
        // the width is kept: the pane drawn again is as wide
        assert_eq!(pane_rect(panel, st.width, 1360, false).w, u(220));
    }

    #[test]
    fn a_tiny_pane_places_what_fits_and_never_panics() {
        for (w, h) in [(0, 0), (10, 10), (60, 50), (90, 130), (200, 40), (320, 5000)] {
            let r = Rect::new(500, 100, w, h);
            let mut st = state(50);
            let (pl, _) = drawn(r, &st, "t.tiny");
            assert!(pl.parts.iter().all(|(p, _)| p.right() <= r.right() && p.bottom() <= r.bottom() || p.w == 0), "{w}x{h}: {:?}", pl.parts);
            st.show(page(10));
            let _ = drawn(r, &st, "t.tiny");
        }
    }

    #[test]
    fn what_was_drawn_somewhere_else_is_not_clicked() {
        let st = state(5);
        let (_, _) = drawn(R, &st, "t.moved");
        assert!(placed("t.moved", R).is_some());
        assert!(placed("t.moved", Rect::new(R.x + 1, R.y, R.w, R.h)).is_none(), "drawn at another place: nothing to click yet");
    }

    fn eyes(n: usize) -> State {
        let rows = (0..n).map(|i| Row::new(&format!("s{i}"), &format!("รูปร่าง {i}"), "").with_eye(i != 1)).collect();
        State { rows, open: true, plain: true, reorder: true, ..State::default() }
    }

    #[test]
    fn a_row_s_eye_is_its_own_button_and_a_hidden_one_is_dim() {
        let mut st = eyes(3);
        let (pl, _) = drawn(R, &st, "t.eyes");
        let eye = find_part(&pl, &Part::Eye(1));
        let row = find_part(&pl, &Part::Row(1));
        assert!(row.contains(eye.x, eye.y) && eye.right() <= row.right(), "the eye sits at the row's end");
        assert_eq!(click(&pl, &mut st, &Part::Eye(1)), Some(Press::Eye("s1".into())));
        assert!(st.moving.is_none(), "the eye is not a row to drag");
        // a press on the row beside the eye is the row's
        assert_eq!(press(&pl, &mut st, row.x + 12, row.y + row.h / 2), Some(Press::Row("s1".into())));
        // no eye: no part for one
        let plain = state(3);
        let (pl, _) = drawn(R, &plain, "t.noeye");
        assert!(!pl.parts.iter().any(|(_, p)| matches!(p, Part::Eye(_))));
        assert_eq!(Part::Eye(4).key(), "e4");
    }

    #[test]
    fn a_row_dragged_is_dropped_before_another_and_a_press_alone_moves_nothing() {
        let mut st = eyes(6);
        let (pl, _) = drawn(R, &st, "t.drag");
        let r0 = find_part(&pl, &Part::Row(0));
        // a press without a drag: the row chosen, nothing moved
        assert_eq!(press(&pl, &mut st, r0.x + 10, r0.y + 5), Some(Press::Row("s0".into())));
        assert!(move_row(&mut st, r0.y + 7));
        assert_eq!(drop_row(&pl, &mut st), None);
        assert!(st.moving.is_none());
        // dragged down past row 3: goes before row 4 (between 3 and 4)
        press(&pl, &mut st, r0.x + 10, r0.y + r0.h / 2);
        let r4 = find_part(&pl, &Part::Row(4));
        assert!(move_row(&mut st, r4.y + 2));
        let (_, _) = drawn(R, &st, "t.drag");
        assert_eq!(drop_row(&pl, &mut st), Some(Press::Moved("s0".into(), 4)));
        // dragged up to the top
        let r3 = find_part(&pl, &Part::Row(3));
        press(&pl, &mut st, r3.x + 10, r3.y + r3.h / 2);
        move_row(&mut st, pl.body.y - 40);
        assert_eq!(drop_row(&pl, &mut st), Some(Press::Moved("s3".into(), 0)));
        // dragged below the last: after it
        press(&pl, &mut st, r0.x + 10, r0.y + r0.h / 2);
        move_row(&mut st, pl.body.bottom() + 400);
        assert_eq!(drop_row(&pl, &mut st), Some(Press::Moved("s0".into(), 6)));
        // dragged to where it is (just above or just below itself): nothing
        let r2 = find_part(&pl, &Part::Row(2));
        press(&pl, &mut st, r2.x + 10, r2.y + r2.h / 2);
        move_row(&mut st, r2.y + r2.h - 2);
        assert_eq!(drop_row(&pl, &mut st), None);
        // a list that is not to be reordered never holds a row
        let mut fixed = state(4);
        let (pl, _) = drawn(R, &fixed, "t.fixed");
        click(&pl, &mut fixed, &Part::Row(1));
        assert!(fixed.moving.is_none() && !move_row(&mut fixed, 900));
    }

    #[test]
    fn rows_dragged_in_a_long_list_scrolled_and_searched_go_by_their_own_places() {
        let mut st = eyes(5_000);
        st.top = 4_990;
        let (pl, _) = drawn(R, &st, "t.long");
        assert_eq!(pl.top, 5_000 - pl.fit);
        let first = pl.top;
        let r = find_part(&pl, &Part::Row(first + 2));
        press(&pl, &mut st, r.x + 10, r.y + r.h / 2);
        move_row(&mut st, pl.body.y - 100);
        assert_eq!(drop_row(&pl, &mut st), Some(Press::Moved(format!("s{}", first + 2), first)), "only up to the first row in view");
        // a search shows rows out of order: a drop goes before the row shown at that place
        st.search = "รูปร่าง 49".into();
        st.top = 0;
        let (pl, _) = drawn(R, &st, "t.long");
        let shown = st.shown();
        let r = find_part(&pl, &Part::Row(shown[2]));
        press(&pl, &mut st, r.x + 10, r.y + r.h / 2);
        move_row(&mut st, pl.body.y + 1);
        assert_eq!(drop_row(&pl, &mut st), Some(Press::Moved(format!("s{}", shown[2]), shown[0])));
    }

    #[test]
    fn a_title_is_typed_in_place_kept_by_enter_or_a_press_away_and_let_go_by_escape() {
        let mut st = eyes(3);
        st.searching = true;
        assert!(st.rename(2));
        assert!(!st.searching, "the keys are the title's now");
        assert!(!st.rename(9));
        assert!(st.rename(2));
        for _ in 0.."รูปร่าง 2".chars().count() {
            assert!(key(None, &mut st, EditKey::Backspace));
        }
        assert!(key(None, &mut st, EditKey::Backspace), "nothing left: still the title's");
        for c in "โลโก้ ไผ่".chars() {
            assert!(key(None, &mut st, EditKey::Char(c)));
        }
        assert!(!key(None, &mut st, EditKey::Enter), "Enter is the program's");
        let (_, p) = drawn(R, &st, "t.rename");
        assert!(p.words.iter().any(|w| w == "โลโก้ ไผ่"), "drawn in its field: {:?}", p.words);
        assert_eq!(finish_rename(&mut st), Some(Press::Renamed("s2".into(), "โลโก้ ไผ่".into())));
        assert_eq!(st.rows[2].title, "โลโก้ ไผ่");
        assert!(st.renaming.is_none());
        // the same words, or none: nothing to write
        st.rename(0);
        assert_eq!(finish_rename(&mut st), None);
        st.rename(0);
        st.renaming.as_mut().unwrap().1 = "   ".into();
        assert_eq!(finish_rename(&mut st), None);
        assert_eq!(st.rows[0].title, "รูปร่าง 0");
        // a press on another row keeps what was typed; a press on the row itself keeps typing
        let (pl, _) = drawn(R, &st, "t.rename");
        st.rename(1);
        key(None, &mut st, EditKey::Char('!'));
        assert_eq!(click(&pl, &mut st, &Part::Row(1)), Some(Press::Shown));
        assert!(st.renaming.is_some());
        assert_eq!(click(&pl, &mut st, &Part::Row(0)), Some(Press::Renamed("s1".into(), "รูปร่าง 1!".into())));
        // a name never grows past its limit
        st.rename(0);
        for _ in 0..NAME_MAX + 50 {
            key(None, &mut st, EditKey::Char('ก'));
        }
        assert_eq!(st.renaming.as_ref().unwrap().1.chars().count(), NAME_MAX);
    }

    /// A pane that answers its own search shows its rows as given, in order, whatever is typed.
    #[test]
    fn a_pane_that_answers_its_own_search_shows_its_rows_in_order() {
        let mut st = State { rows: vec![Row::new("b", "ข้อความ ข", ""), Row::new("a", "อื่น", ""), Row::new("c", "ข", "")], search: "ข".into(), ..State::default() };
        assert_ne!(st.shown(), [0, 1, 2], "the search box's own filter");
        st.own_search = true;
        assert_eq!(st.shown(), [0, 1, 2]);
        // nothing found: said so, not "no rows yet"
        st.rows.clear();
        st.open = true;
        let mut p = Mono::default();
        draw(&mut p, R, &parse("การนำทาง | ค้นหาในเอกสาร"), Some(&st), &Theme::default(), "t.empty", &|_| 0.0);
        assert!(p.words.iter().any(|w| w.contains("«ข»")) && !p.words.iter().any(|w| w == NO_ROWS), "{:?}", p.words);
    }
}
