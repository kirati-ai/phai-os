//! A menu that drops down from a button, as a web browser's ⋮ menu does: rows with an icon,
//! words and their shortcut keys, lines between groups, and rows of small buttons (zoom: − 100% +).
//! The program opens it ([`crate::Live::menu`]) under its button; phai-app draws it over the form,
//! lights the row under the pointer, sends a click on a row to the program (`Program::menu`) and
//! closes it on a click outside or Escape. The owner, 2026-12-04: "คลิกแล้ว มีเมนู ด้านข้าง แบบนี้
//! เอาทั้งหมดเลย ถ้าเป็นไปได้".
//!
//! A font menu as Word's (phai-office's ใบไผ่, 2026-12-07): headings over its groups
//! ([`MenuItem::heading`]), each font's name in its own face ([`MenuItem::face`]) with a sample at
//! the row's end ([`MenuItem::sample`]), and hundreds of rows: a menu taller than its window is cut
//! to the window and scrolls (the wheel, ↑ ↓ PageUp PageDown Home End with the lit row kept in
//! view, small arrows at its top and bottom). Only the rows in view are drawn; nothing is kept per
//! row, so thousands of rows cost a walk down the list and no more.
//!
//! A grid to choose a size on (Word's Insert Table: ten squares across, eight down, the words over
//! it changing to `ตาราง 3x2` as the pointer moves; phai-office's ใบไผ่, 2026-12-08): a row made by
//! [`MenuItem::grid`]. A click on a square sends `<id>:<columns>x<rows>` (`table_grid:3x2`), the
//! squares from the top left to the pointer lit. The pointer's square is found as phai-app asks
//! for the springs to light ([`Menu::hover_key`]) and kept in [`Menu::grid_at`].
//!
//! A row of pictures to choose from (a spreadsheet's table styles under Format as Table: each style
//! a small drawn table; phai-office's ปล้องไผ่, 2026-12-08): [`MenuItem::cards`], each card its own
//! id, words (said when the pointer rests on it) and picture; headings between rows of cards make
//! the gallery's sections. The menu is as wide as its widest row of cards.
//!
//! A gallery of icons (Word's แทรก > รูปร่าง: a hundred and seventy shapes in nine groups; phai-office's
//! ใบไผ่, 2026-12-09): a row of cards with the class `icons` has no paper or rim round each card; its
//! pictures are masks (only their alpha is read) drawn in the theme's words colour, so one picture
//! serves every theme; the card under the pointer is lit as a row is. With the class `x2` a row's
//! pictures are made at twice the size they are shown, sharp on a screen up to twice as fine. In
//! every row of cards, the card under the pointer says its words in a tip under it (over it at the
//! menu's foot), once its light is more than half on.

use crate::{fit, fit_face, rgba, Painter, Picture, Rect, Rgb, Theme};

/// A card in a row of pictures ([`MenuItem::cards`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// What a click on it sends the program.
    pub id: String,
    /// Its name (its tip).
    pub words: String,
    pub picture: Picture,
    /// The one in force (a table's style): ringed in the accent.
    pub chosen: bool,
}

impl Card {
    /// A colour's square in a row of class `swatches` (a colour menu: Word's font colour, its
    /// theme colours and their tints): `rgb` is its colour (the picture holds only that), `words`
    /// its name (`น้ำเงิน, สีเน้น 1, อ่อนลง 40%`), said in a tip.
    pub fn swatch(id: &str, words: &str, rgb: Rgb, chosen: bool) -> Card {
        Card { id: id.into(), words: words.into(), picture: Picture::new(1, 1, vec![rgb.0, rgb.1, rgb.2, 255]), chosen }
    }
    /// A swatch's colour: its picture's first pixel.
    fn colour(&self) -> Rgb {
        match self.picture.rgba.get(..3) {
            Some(&[r, g, b]) => (r, g, b),
            _ => (255, 255, 255),
        }
    }
}

/// One row of a menu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuItem {
    /// What a click on it sends the program; empty with no words: a line between groups.
    pub id: String,
    pub words: String,
    /// Phai's icon before the words (none: room left for one).
    pub icon: String,
    /// Its shortcut, shown quietly on the right (`Ctrl+T`).
    pub keys: String,
    /// Small buttons on the right of the row, (id, words): an empty id is words only (`100%`); words
    /// starting with `@` are Phai's icon of that name.
    pub parts: Vec<(String, String)>,
    /// The choice in force among a few (a file manager's view): a dot of the accent at its end.
    pub checked: bool,
    /// Not to be chosen now (วาง with nothing copied): its words quiet, a click does nothing.
    pub off: bool,
    /// A heading over a group (`ฟอนต์ของธีม`, `ใช้ล่าสุด`): small, dim, bold words; nothing to
    /// choose, the keys pass it by.
    pub heading: bool,
    /// Words at the row's right end, dim, in the row's face (a font's sample: `สวัสดี`,
    /// `(เนื้อความ)`).
    pub sample: String,
    /// The font face its words are drawn in (a font menu: each font in itself); empty: the
    /// menu's own. A painter that cannot load faces draws them in its own.
    pub face: String,
    /// A grid of squares to choose a size on: (columns, rows), (0, 0) for an ordinary row. The row
    /// is `words` over the squares; see [`MenuItem::grid`].
    pub grid: (u8, u8),
    /// Chosen, it keeps the menu open (a tick in a list of values: a spreadsheet's filter): the
    /// program hears of it as of a row's small button ([`MenuHit::Part`]) and may change the
    /// open menu's rows (`live.menu`).
    pub stays: bool,
    /// A row of pictures to choose one of ([`MenuItem::cards`]); empty for any other row.
    pub cards: Vec<Card>,
    /// A second line under its words, dim and smaller (Word's print settings: `พิมพ์ทุกหน้า` over
    /// `ทั้งเอกสาร`): the row is two lines tall and its icon is Studio's colour icon, larger
    /// ([`MenuItem::detail`]).
    pub detail: String,
    /// A small picture where the icon goes (Word's ระยะขอบ: a page with its margins; คอลัมน์: a page in
    /// columns), the words beside it and [`MenuItem::detail`] under them; the row as tall as it needs.
    pub picture: Option<Picture>,
    /// Its look's classes, as a control's: `tile tile-red` draws its icon white on a tile of that
    /// colour (Look 2's menus: Phai Desktop's Phai menu; [`crate::modern::TILES`]).
    pub class: String,
    /// A menu of its own that opens beside it while the pointer is on its row or in it (รายการล่าสุด's
    /// programs); empty for any other row. Its row has an arrow at its end and chooses nothing.
    pub sub: Vec<MenuItem>,
}

/// The room round a card's picture, and between cards.
const CARD_PAD: i32 = 4;
const CARD_GAP: i32 = 4;
/// A colour square of a `swatches` row, and the room round it for its ring.
const SWATCH: i32 = 18;
/// Room under a card of a row of class `named` for its name (Word's themes: the name under each).
const NAME_H: i32 = 18;
const SWATCH_PAD: i32 = 3;

impl MenuItem {
    /// A row of picture cards (Format as Table's styles): a click on one sends its id.
    pub fn cards(cards: Vec<Card>) -> MenuItem {
        MenuItem { cards, ..MenuItem::default() }
    }
    /// A card's size in this row: the largest picture as shown (half its pixels with the class
    /// `x2`) and its room.
    fn card_size(&self) -> (i32, i32) {
        if self.is("swatches") {
            return (SWATCH + 2 * SWATCH_PAD, SWATCH + 2 * SWATCH_PAD);
        }
        let (w, h) = self.shown_size();
        (w + 2 * CARD_PAD, h + 2 * CARD_PAD + if self.is("named") { NAME_H } else { 0 })
    }
    /// The largest picture of this row as it is shown.
    fn shown_size(&self) -> (i32, i32) {
        let w = self.cards.iter().map(|c| c.picture.w as i32).max().unwrap_or(0);
        let h = self.cards.iter().map(|c| c.picture.h as i32).max().unwrap_or(0);
        if self.is("x2") {
            ((w + 1) / 2, (h + 1) / 2)
        } else {
            (w, h)
        }
    }
    /// Where each card of this row lies in the row's place `r`.
    pub fn card_rects(&self, r: Rect) -> Vec<Rect> {
        let (w, h) = self.card_size();
        (0..self.cards.len() as i32).map(|i| Rect::new(r.x + 6 + i * (w + CARD_GAP), r.y + (r.h - h) / 2, w, h)).collect()
    }
    pub fn new(id: &str, words: &str) -> MenuItem {
        MenuItem { id: id.into(), words: words.into(), ..MenuItem::default() }
    }
    /// A line between groups.
    pub fn line() -> MenuItem {
        MenuItem::default()
    }
    pub fn icon(mut self, name: &str) -> MenuItem {
        self.icon = name.into();
        self
    }
    pub fn keys(mut self, k: &str) -> MenuItem {
        self.keys = k.into();
        self
    }
    pub fn parts(mut self, parts: &[(&str, &str)]) -> MenuItem {
        self.parts = parts.iter().map(|(i, w)| (i.to_string(), w.to_string())).collect();
        self
    }
    /// With the dot of the choice in force (`on`).
    pub fn checked(mut self, on: bool) -> MenuItem {
        self.checked = on;
        self
    }
    /// Not to be chosen now (`off`).
    pub fn off(mut self, off: bool) -> MenuItem {
        self.off = off;
        self
    }
    /// Chosen, the menu stays open ([`MenuItem::stays`]).
    pub fn stays(mut self) -> MenuItem {
        self.stays = true;
        self
    }
    /// With a second line `words` under its words: a row two lines tall, its icon in colour.
    /// With a small picture where the icon goes ([`MenuItem::picture`]).
    pub fn picture(mut self, pic: Picture) -> MenuItem {
        self.picture = Some(pic);
        self
    }
    pub fn detail(mut self, words: &str) -> MenuItem {
        self.detail = words.into();
        self
    }
    /// With the classes `class` (`tile tile-red`: its icon on a red tile).
    pub fn class(mut self, class: &str) -> MenuItem {
        self.class = class.into();
        self
    }
    /// With a menu of its own, `items`, opening beside it ([`MenuItem::sub`]).
    pub fn sub(mut self, items: Vec<MenuItem>) -> MenuItem {
        self.sub = items;
        self
    }
    /// Whether its classes say `name`.
    fn is(&self, name: &str) -> bool {
        self.class.split_whitespace().any(|c| c == name)
    }
    /// A heading over a group: small, dim, bold `words`, nothing to choose.
    pub fn heading(words: &str) -> MenuItem {
        MenuItem { words: words.into(), heading: true, ..MenuItem::default() }
    }
    /// With `words` at the row's right end, dim (a font's sample).
    pub fn sample(mut self, words: &str) -> MenuItem {
        self.sample = words.into();
        self
    }
    /// With its words (and sample) drawn in the font face `name`.
    pub fn face(mut self, name: &str) -> MenuItem {
        self.face = name.into();
        self
    }
    /// A grid of `cols` x `rows` squares to choose a size on, `words` over it (`แทรกตาราง`); as the
    /// pointer moves over the squares the words become `sample` and the size (`ตาราง 3x2`, or just
    /// `3x2` with no sample). A click sends `<id>:<cols>x<rows>`.
    pub fn grid(id: &str, words: &str, cols: u8, rows: u8) -> MenuItem {
        MenuItem { id: id.into(), words: words.into(), grid: (cols.clamp(1, 32), rows.clamp(1, 32)), ..MenuItem::default() }
    }
    fn is_line(&self) -> bool {
        !self.heading && self.id.is_empty() && self.words.is_empty() && self.cards.is_empty()
    }
    /// What the keys may light and Enter choose: a row of words, not off, without small buttons.
    fn choosable(&self) -> bool {
        !self.heading && !self.is_line() && !self.off && self.parts.is_empty() && self.grid.0 == 0 && self.cards.is_empty() && self.sub.is_empty()
    }
    /// Its height: a line's, a heading's or a row's (`rows`: [`row`] and [`head`], asked once).
    fn tall(&self, rows: (i32, i32)) -> i32 {
        if self.grid.0 > 0 {
            rows.0 + self.grid.1 as i32 * GRID + 10
        } else if !self.cards.is_empty() {
            // a colour's tints and shades lie close under it, a column of one colour (Word's palette)
            self.card_size().1 + if self.is("tints") { 0 } else { CARD_GAP }
        } else if self.is_line() {
            LINE
        } else if self.heading {
            rows.1
        } else if let Some(pic) = &self.picture {
            (pic.h as i32 + 10).max(if self.detail.is_empty() { rows.0 } else { two() })
        } else if !self.detail.is_empty() {
            two()
        } else {
            rows.0
        }
    }
}

/// A key for an open menu ([`Menu::key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    /// Into the side menu of the lit row, and back out of it.
    Right,
    Left,
    /// Chooses the lit row.
    Enter,
}

/// How the pointer goes to a side menu ([`Menu::point`]). No part of what a menu is: two menus are equal whatever it says.
#[derive(Debug, Clone, Default)]
pub struct Aim {
    /// Where the pointer was the last time it was asked about.
    at: Option<(i32, i32)>,
    /// When it last came nearer the side menu, over rows that are not its own.
    near: Option<std::time::Instant>,
    /// The side menu was opened by a key: a pointer that lies still does not close it.
    keys: bool,
}

impl PartialEq for Aim {
    fn eq(&self, _: &Aim) -> bool {
        true
    }
}

/// How long the pointer may rest on another row on its way to a side menu before that row has it.
const AIM: std::time::Duration = std::time::Duration::from_millis(250);

/// Whether (x, y) lies in the triangle from `from` to the near edge of the side menu `side`, a little wider than its height:
/// where a pointer passes that goes to any of its rows.
fn toward(from: (i32, i32), side: Rect, x: i32, y: i32) -> bool {
    let edge = if side.x >= from.0 { side.x } else { side.right() };
    let (far, gone) = ((edge - from.0) as i64, (x - from.0) as i64);
    if gone == 0 || far == 0 || gone.signum() != far.signum() || gone.abs() > far.abs() {
        return false;
    }
    let (far, gone) = (far.abs(), gone.abs());
    let at = |to: i32| from.1 as i64 * far + (to as i64 - from.1 as i64) * gone;
    (at(side.y - 8)..=at(side.bottom() + 8)).contains(&(y as i64 * far))
}

/// The square of a grid row under the pointer, set through `&Menu` (the window is drawn from several
/// threads, so it is an atomic rather than a `Cell`).
#[derive(Debug)]
pub struct GridAt(std::sync::atomic::AtomicU16);

impl Default for GridAt {
    fn default() -> GridAt {
        GridAt(std::sync::atomic::AtomicU16::new(GridAt::NONE))
    }
}

impl GridAt {
    const NONE: u16 = u16::MAX;

    /// (column, row) from 0, or none.
    pub fn get(&self) -> Option<(u8, u8)> {
        let v = self.0.load(std::sync::atomic::Ordering::Relaxed);
        (v != Self::NONE).then_some(((v >> 8) as u8, v as u8))
    }

    pub fn set(&self, at: Option<(u8, u8)>) {
        self.0.store(at.map_or(Self::NONE, |(c, r)| (c as u16) << 8 | r as u16), std::sync::atomic::Ordering::Relaxed);
    }
}

impl Clone for GridAt {
    fn clone(&self) -> GridAt {
        let g = GridAt::default();
        g.set(self.get());
        g
    }
}

impl PartialEq for GridAt {
    fn eq(&self, other: &GridAt) -> bool {
        self.get() == other.get()
    }
}

/// A menu open in the window: its rows, its top-right corner (under the button that opened it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Menu {
    pub items: Vec<MenuItem>,
    pub right: i32,
    pub top: i32,
    pub width: i32,
    /// The menu bar's title that opened it (its menu's name), lit while it is open; empty when a
    /// button opened it.
    pub from: String,
    /// How far its rows are scrolled up, in pixels (a menu taller than its window); kept within
    /// reach wherever it is used, so a window grown or rows taken away never leave it past the end.
    pub scroll: i32,
    /// The row lit by the keys (↑ ↓), by its index ([`Menu::key`], [`Menu::light`]).
    pub lit: Option<usize>,
    /// The square of a grid row the pointer is over, (column, row) from 0, kept while the pointer
    /// is asked about ([`Menu::hover_key`]); none off the squares.
    pub grid_at: GridAt,
    /// The top of what opened it (a cell, a button), when the menu may go above it: a menu that does
    /// not fit below is then put with its bottom there (a spreadsheet's list near the window's
    /// bottom opens upward from its cell), not over what opened it.
    pub above: Option<i32>,
    /// The row whose side menu is open ([`MenuItem::sub`], [`Menu::point`]), by its index.
    pub sub_open: Option<usize>,
    /// The row lit by the keys in the side menu, by its index there.
    pub sub_lit: Option<usize>,
    /// How the pointer goes to the side menu.
    pub aim: Aim,
    /// The title it hangs from, joined to it as one sheet ([`Menu::hanging`]).
    pub tab: Option<Rect>,
    /// Where it may lie when that is not the form's area (a top bar's menu: the screen under it).
    pub room: Option<Rect>,
}

/// Where an open menu lies in a window ([`Menu::frame`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuFrame {
    /// Its paper.
    pub paper: Rect,
    /// Where its rows show (a menu that scrolls: between its arrows).
    pub view: Rect,
    /// The small arrows at its top and bottom, when it is taller than the room it has.
    pub up: Option<Rect>,
    pub down: Option<Rect>,
    /// How tall all its rows are together.
    pub content: i32,
    /// How far they are scrolled, kept within reach.
    pub scroll: i32,
}

impl MenuFrame {
    /// As far as the rows scroll: the last row at the view's bottom.
    pub fn max_scroll(&self) -> i32 {
        (self.content - self.view.h).max(0)
    }
}

/// What a click does to an open menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuHit {
    /// A row chosen: its id (the menu closes).
    Item(String),
    /// One of a row's small buttons: its id; the menu stays open (zoom − +, as Chrome's).
    Part(String),
    /// On the menu but on nothing to choose (a line, its words): it stays open.
    Inside,
    /// Outside it: it closes.
    Outside,
}

/// A menu's row: 30 px for Studio's own size, the desktop's when the program follows it.
fn row() -> i32 {
    crate::desktop::room(30)
}
/// A heading's row: 24 px, grown with the desktop's words as [`row`] is.
fn head() -> i32 {
    crate::desktop::room(24)
}
/// A row with a second line ([`MenuItem::detail`]): 54 px, grown as [`row`] is.
fn two() -> i32 {
    crate::desktop::room(54)
}
/// The small arrows at a scrolling menu's top and bottom.
fn arrow() -> i32 {
    crate::desktop::room(16)
}
/// How fast the rows go by while the pointer rests on an arrow: rows a second.
const REST_ROWS: f32 = 15.0;
/// Rows a notch of the wheel moves.
const WHEEL_ROWS: i32 = 3;
const LINE: i32 = 9;
/// A grid's squares are this far apart (20 px and a 2 px gap).
const GRID: i32 = 22;
const PAD: i32 = 8;
const PART_W: i32 = 42;

/// The letters of `words` that take room (Thai marks above and below do not).
fn letters(words: &str) -> i32 {
    words.chars().filter(|c| !matches!(*c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)).count() as i32
}

/// A small button's width for its words: 8 px a letter (Thai marks not counted) and room round them.
fn part_w(words: &str) -> i32 {
    (letters(words) * crate::desktop::room(8) + 18).max(PART_W)
}

/// How wide a shortcut's keys are drawn as small caps (`Ctrl+Shift+N`: three caps, 4 apart).
fn caps_w(keys: &str) -> i32 {
    keys.split('+').map(|k| letters(k) * 6 + 10).sum::<i32>() + 4 * (keys.split('+').count() as i32 - 1)
}

/// A title of a menu bar: the name of its menu in the form (`[[menu]] label = "file"`), or what a
/// click on it means to the program (`start`, `clock`); its words; Phai's icon before them; and
/// whether it sits at the bar's right end (the language, the sound, the clock: a top bar's status).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BarTitle {
    pub name: String,
    pub words: String,
    pub icon: String,
    pub right: bool,
}

/// A menu bar's titles from its panel's words, one a line: `file | ไฟล์` (the menu's name, then
/// the words shown); a line of words alone is both. Words starting with `@` begin with Phai's
/// icon of that name (`start | @mark ไผ่`, `sound | @sound-16 40%`, `lang | @lang-th`). A line `>`
/// sends the titles after it to the bar's right end, in their order (a desktop's top bar: the
/// language, the sound, the clock).
pub fn bar_titles(text: &str) -> Vec<BarTitle> {
    let mut right = false;
    let mut v = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if l == ">" {
            right = true;
            continue;
        }
        let (name, words) = match l.split_once('|') {
            Some((name, words)) => (name.trim(), words.trim()),
            None => (l, l),
        };
        let (icon, words) = match words.strip_prefix('@') {
            Some(rest) => match rest.split_once(char::is_whitespace) {
                Some((icon, w)) => (icon, w.trim()),
                None => (rest, ""),
            },
            None => ("", words),
        };
        // a line without `|` is named by its words, or by its icon when it has no words
        let name = if l.contains('|') { name } else if words.is_empty() { icon_parts(icon).0 } else { words };
        v.push(BarTitle { name: name.to_string(), words: words.to_string(), icon: icon.to_string(), right });
    }
    v
}

/// What a program says of a menu bar while it runs (a desktop's top bar; phai-os's request 6,
/// lifted from phai-display's own bar, `shell::menubar` and its drawing): by title name, which
/// are lit as an open menu's, faint, warning, ringed, underlined or hidden; a level filled inside
/// a title's icon; the open windows as tabs after the left titles; how much larger the words are.
/// With none of it ([`crate::Live::bars`] has nothing for the bar) the bar is as its words say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bar {
    /// Lit as an open menu's title (phai-display's program panel open: `start`).
    pub on: Vec<String>,
    /// Drawn faint (the sound muted).
    pub faint: Vec<String>,
    /// Its icon in amber (the battery low).
    pub warn: Vec<String>,
    /// On a ringed pill: something there to do (the drives to take off safely).
    pub ringed: Vec<String>,
    /// A short accent line under its icon (Caps Lock on, under the A).
    pub under: Vec<String>,
    /// A small red dot at its icon's upper right: something there is not read yet (Phai Desktop's bell).
    pub dots: Vec<String>,
    /// Not shown and given no room (no battery, no sound; the installer's bar).
    pub hidden: Vec<String>,
    /// A level, 0 to 1, filled inside the title's icon: the box a battery icon has (Phai's
    /// `battery-16`: 3 px in, 6 down, 8 wide, 4 high), in the accent colour.
    pub levels: Vec<(String, f32)>,
    /// The open windows as tabs after the left titles, in the order given (the owner, 2026-12-05:
    /// "โปรแกรมก้ไปซ้อนๆ กันที่ taskbar ด้านบน ให้คลิกเลือกได้"): each as wide as the room allows
    /// between 72 and 136 px; what does not fit has no tab.
    pub tabs: Vec<BarTab>,
    /// How much larger than Phai's own the words are (the desktop's text size over 13 px, as
    /// phai-display's แผงควบคุม sets it); 0 or 1: Phai's own. The painter draws the words that much
    /// larger; the titles' room grows with them here.
    pub text_k: f32,
}

/// A window's tab on a menu bar ([`Bar::tabs`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarTab {
    /// What a click on it names ([`crate::Form::bar_hit`], as a title's name).
    pub name: String,
    pub words: String,
    /// Its program's icon: the program's colour icon where the painter has one ([`Painter::app_icon`]).
    pub icon: String,
    /// In front: on an accent pill.
    pub front: bool,
    /// Minimized: its words faint, no pill.
    pub faint: bool,
}

impl Bar {
    fn has(list: &[String], name: &str) -> bool {
        list.iter().any(|n| n == name)
    }

    fn k(&self) -> f32 {
        if self.text_k > 0.0 && self.text_k.is_finite() { self.text_k } else { 1.0 }
    }

    fn level(&self, name: &str) -> Option<f32> {
        self.levels.iter().find(|(n, _)| n == name).map(|(_, v)| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })
    }
}

/// A size that holds words, grown by `k`: never below what the smallest text (11 px of 13) needs.
fn grown(v: i32, k: f32) -> i32 {
    ((v as f32 * k).round() as i32).max(v * 11 / 13)
}

/// The tabs' narrowest and widest, and the room between them.
const TAB_MIN: i32 = 72;
const TAB_MAX: i32 = 136;
const TAB_GAP: i32 = 4;

/// A title's icon without its colour word (`mark-18:accent`: `mark-18`), and the word.
fn icon_parts(icon: &str) -> (&str, &str) {
    icon.split_once(':').unwrap_or((icon, ""))
}

/// An icon's size from its name's end (`mark-18`: 18), else 16.
fn icon_px(name: &str) -> i32 {
    name.rsplit_once('-').and_then(|(_, n)| n.parse::<i32>().ok()).filter(|n| (10..=48).contains(n)).unwrap_or(16)
}

/// How many letters' room `words` take in a title: a space, a dot, a comma or a colon half of
/// one (a clock's `อ. 8 ธ.ค.  20:59` is not as wide as sixteen letters), Thai marks none.
fn units(words: &str) -> f32 {
    words.chars().filter(|c| !matches!(*c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)).map(|c| if matches!(c, ' ' | '.' | ',' | ':' | ';') { 0.5 } else { 1.0 }).sum()
}

/// A title's width: 8 px a letter (grown with the words; [`units`]), room round them, the icon
/// and 4 more before them (an icon alone: 32).
fn title_w(t: &BarTitle, k: f32) -> i32 {
    let ic = icon_px(icon_parts(&t.icon).0) + 4;
    let words = (units(&t.words) * grown(8, k) as f32).round() as i32;
    match (t.icon.is_empty(), t.words.is_empty()) {
        (false, true) => 32.max(ic + 12),
        (false, false) => words + 22 + ic,
        _ => words + 22,
    }
}

/// Each title's place in a menu bar `r`: the left ones side by side from its left, the right ones
/// from its right end; a left title that would run into the right ones is not shown (None), nor
/// a right one past the bar's left edge, so a narrow window keeps its status and loses menus last
/// to first.
pub fn bar_places(r: Rect, titles: &[BarTitle]) -> Vec<Option<Rect>> {
    bar_layout(r, titles, &Bar::default()).titles
}

/// Where a bar's titles and window tabs are ([`bar_layout`]).
#[derive(Debug, Clone, PartialEq)]
pub struct BarPlaces {
    /// Each title's place (None: not shown).
    pub titles: Vec<Option<Rect>>,
    /// The first tabs' places, as many as fit.
    pub tabs: Vec<Rect>,
}

/// [`bar_places`] with what the program says of the bar: hidden titles take no room, the room
/// grows with the words, and the tabs share what is left between the left titles and the right
/// end (10 px after the one, 12 before the other).
pub fn bar_layout(r: Rect, titles: &[BarTitle], bar: &Bar) -> BarPlaces {
    let k = bar.k();
    let h = (r.h - 6).clamp(1, grown(26, k));
    let y = r.y + (r.h - h) / 2;
    let mut places = vec![None; titles.len()];
    let shown = |t: &BarTitle| !Bar::has(&bar.hidden, &t.name);
    let mut x = r.right() - 6;
    let mut right_at = None;
    for (i, t) in titles.iter().enumerate().rev().filter(|(_, t)| t.right && shown(t)) {
        let w = title_w(t, k);
        if x - w < r.x + 6 {
            break;
        }
        x -= w;
        places[i] = Some(Rect::new(x, y, w, h));
        right_at = Some(x);
        x -= 2;
    }
    let end = x - 6;
    let mut x = r.x + 6;
    let mut left_end = None;
    for (i, t) in titles.iter().enumerate().filter(|(_, t)| !t.right && shown(t)) {
        let w = title_w(t, k);
        if x + w > end {
            break;
        }
        places[i] = Some(Rect::new(x, y, w, h));
        left_end = Some(x + w);
        x += w + 2;
    }
    let mut tabs = Vec::new();
    if !bar.tabs.is_empty() {
        let left = left_end.unwrap_or(r.x) + 10;
        let right = right_at.unwrap_or(r.right()) - 12;
        let room = right - left;
        if room >= TAB_MIN {
            let n = bar.tabs.len().min(((room + TAB_GAP) / (TAB_MIN + TAB_GAP)) as usize).max(1);
            let tw = ((room + TAB_GAP) / n as i32 - TAB_GAP).clamp(TAB_MIN, TAB_MAX);
            tabs = (0..n as i32).map(|j| Rect::new(left + j * (tw + TAB_GAP), r.y + 3, tw, (r.h - 6).max(1))).collect();
        }
    }
    BarPlaces { titles: places, tabs }
}

/// Amber: a title that warns (the battery low).
const WARN: Rgb = (251, 191, 36);

/// Red: something not read yet ([`Bar::dots`]).
const DOT: Rgb = (239, 68, 68);

/// Draws a menu bar: its titles, the one whose menu is open (`open`, or lit by the program) on a
/// light pill, the one under the pointer (`lit`, 0 to 1; the tabs after the titles) a fainter
/// one; a thin line under the bar. A desktop's top bar (`top`, class `menubar top`) lies on
/// frosted glass, its line the panel's rim.
pub fn draw_bar(p: &mut dyn Painter, r: Rect, titles: &[BarTitle], open: &str, t: &Theme, lit: &dyn Fn(usize) -> f32) {
    draw_bar_with(p, r, titles, open, t, lit, &Bar::default(), false)
}

/// [`draw_bar`] with what the program says of the bar ([`Bar`]), on glass when `top`.
#[allow(clippy::too_many_arguments)]
pub fn draw_bar_with(p: &mut dyn Painter, r: Rect, titles: &[BarTitle], open: &str, t: &Theme, lit: &dyn Fn(usize) -> f32, bar: &Bar, top: bool) {
    if top {
        // past the screen's edges, so the frost's blur has no seam at them
        p.glass(Rect::new(r.x - 20, r.y - 20, r.w + 40, r.h + 20), 0.0, 0.5, 0.0);
        // its line the person's look's rim when one is set (deep green stayed under a light look)
        let line = if t.glass && crate::look::palette().is_some() { crate::look::rim(110) } else if t.glass { 0xFF2E_5C46 } else { t.lit(60) };
        p.fill(Rect::new(r.x, r.bottom() - 1, r.w, 1), line);
    } else {
        p.fill(Rect::new(r.x, r.bottom() - 1, r.w, 1), if t.glass { crate::look::rim(34) } else { t.lit(60) });
    }
    let places = bar_layout(r, titles, bar);
    let accent = t.accent;
    for (i, (title, place)) in titles.iter().zip(places.titles.iter().copied()).enumerate() {
        let Some(place) = place else { continue };
        let on = (!open.is_empty() && title.name == open) || Bar::has(&bar.on, &title.name);
        draw_title(p, place, title, t, bar, if on { 1.0 } else { lit(i) * 0.6 });
    }
    // the windows' tabs: the one in front on an accent pill, the rest faintly; the program's
    // colour icon, then its name, cut with … when too long; a minimized one's name faint
    for (j, (tr, tab)) in places.tabs.iter().zip(&bar.tabs).enumerate() {
        if tab.front && !tab.faint {
            let (rim, fill) = (t.lit(70), rgba(accent.0, accent.1, accent.2, 60));
            p.round(*tr, 6.0, &mut |_, _, d| if d > -1.2 { rim } else { fill });
        } else {
            let a = 12.0 + lit(titles.len() + j) * 24.0;
            p.round(*tr, 6.0, &mut |_, _, _| t.lit(a as u8));
        }
        let mut x = tr.x + 8;
        if !tab.icon.is_empty() {
            p.app_icon(&tab.icon, Rect::new(tr.x + 6, tr.y + (tr.h - 16) / 2, 16, 16), t.text);
            x = tr.x + 27;
        }
        let tsize = crate::desktop::or_own(12.0);
        let words = fit(p, &tab.words, tsize, false, (tr.right() - 8 - x) as f32);
        let base = tr.y + (tr.h as f32 / 2.0 + tsize * 0.42).round() as i32;
        p.text(&words, tsize, x, base, if tab.faint { t.dim } else { t.text }, false);
    }
}

/// Title `name` of a bar `r` drawn alone, at its place, as the bar draws it (not lit): a menu that
/// hangs from it lays its own sheet over the title and draws it again on it (phai-display's Phai
/// menu under ไผ่). Nothing when the bar has no such title shown.
pub fn draw_bar_title(p: &mut dyn Painter, r: Rect, titles: &[BarTitle], name: &str, t: &Theme, bar: &Bar) {
    let places = bar_layout(r, titles, bar);
    if let Some((title, Some(place))) = titles.iter().zip(places.titles).find(|(x, _)| x.name == name) {
        draw_title(p, place, title, t, bar, 0.0);
    }
}

/// One title at its place: its ring, its light (`k`, 0 to 1), its icon in its colour with a
/// level in it or a line under it, its words.
fn draw_title(p: &mut dyn Painter, place: Rect, title: &BarTitle, t: &Theme, bar: &Bar, k: f32) {
    let accent = t.accent;
    let size = crate::desktop::or_own(13.0);
    let has = |l: &[String]| Bar::has(l, &title.name);
    if has(&bar.ringed) {
        let (rim, fill) = (t.lit(70), rgba(accent.0, accent.1, accent.2, 26));
        p.round(place, 6.0, &mut |_, _, d| if d > -1.2 { rim } else { fill });
    }
    if k > 0.01 {
        let a = (if t.glass { 40.0 } else { 34.0 } * k) as u8;
        p.round(place, 7.0, &mut |_, _, _| t.lit(a));
    }
    let faint = has(&bar.faint);
    let words_col = if faint { t.dim } else { t.text };
    let (icon, colour) = icon_parts(&title.icon);
    let px = icon_px(icon);
    let icon_col = if has(&bar.warn) {
        WARN
    } else if faint {
        t.dim
    } else if colour == "accent" {
        accent
    } else {
        t.text
    };
    let iy = place.y + (place.h - px) / 2;
    // `own`: the picture in its own colours, a logo's (`mark-18:own` is the painter's colour icon "mark"); else one colour
    let own = colour == "own" && !faint && !has(&bar.warn);
    let draw = |p: &mut dyn Painter, ix: i32| match icon.rsplit_once('-') {
        Some((name, _)) if own => p.app_icon(name, Rect::new(ix, iy, px, px), t.text),
        _ => p.icon(icon, ix, iy, icon_col),
    };
    // a level inside the icon (a battery's), and a line under it (Caps Lock)
    let marks = |p: &mut dyn Painter, ix: i32| {
        if let Some(v) = bar.level(&title.name).filter(|_| !has(&bar.warn)) {
            let fill = (v * 8.0).round() as i32;
            if fill > 0 {
                p.fill(Rect::new(ix + 3, iy + 6, fill, 4), Theme::solid(accent));
            }
        }
        if has(&bar.under) {
            p.fill(Rect::new(ix + px / 2 - 4, iy + px + 1, 8, 2), Theme::solid(accent));
        }
        if has(&bar.dots) {
            p.round(Rect::new(ix + px - 6, iy - 1, 7, 7), 3.5, &mut |_, _, _| Theme::solid(DOT));
        }
    };
    if title.words.is_empty() {
        let ix = place.x + (place.w - px) / 2;
        draw(p, ix);
        marks(p, ix);
        return;
    }
    let words = fit(p, &title.words, size, false, (place.w - 12) as f32);
    let w = p.width(&words, size, false) as i32;
    let base = place.y + (place.h as f32 / 2.0 + size * 0.42).round() as i32;
    let x = if icon.is_empty() {
        place.x + (place.w - w) / 2
    } else {
        let left = place.x + (place.w - w - px - 4) / 2;
        draw(p, left);
        marks(p, left);
        left + px + 4
    };
    p.text(&words, size, x, base, words_col, false);
}

/// The bar's words with title `name`'s icon changed to `icon` (its colour word kept when `icon`
/// has none): the sound's speaker by its level, the battery charging, the language typed. The
/// words as they were when no title has that name; an empty `icon` takes the icon away.
pub fn set_bar_icon(text: &str, name: &str, icon: &str) -> String {
    let icon = icon.trim().trim_start_matches('@');
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        let t = bar_titles(l);
        match t.first() {
            Some(t) if l != ">" && t.name == name => {
                let colour = icon_parts(&t.icon).1;
                let icon = if icon.is_empty() || icon.contains(':') || colour.is_empty() { icon.to_string() } else { format!("{icon}:{colour}") };
                let icon = if icon.is_empty() { String::new() } else { format!("@{icon} ") };
                out.push(format!("{name} | {icon}{}", t.words).trim_end().to_string());
            }
            _ => out.push(line.to_string()),
        }
    }
    out.join("\n")
}

/// The bar's words with title `name`'s words changed to `words` (its icon kept): a clock's minute
/// turning, the sound's level. The words as they were when no title has that name. A `@` the new
/// words start with is dropped (it would read as an icon), a line break or `|` is a space.
pub fn set_bar_words(text: &str, name: &str, words: &str) -> String {
    let words = words.trim_start_matches('@');
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        let t = bar_titles(l);
        match t.first() {
            Some(t) if l != ">" && t.name == name => {
                let icon = if t.icon.is_empty() { String::new() } else { format!("@{} ", t.icon) };
                out.push(format!("{name} | {icon}{}", words.replace(['\n', '\r', '|'], " ")).trim_end().to_string());
            }
            _ => out.push(line.to_string()),
        }
    }
    out.join("\n")
}

impl Menu {
    /// A menu whose top-right corner is at (`right`, `top`).
    pub fn new(items: Vec<MenuItem>, right: i32, top: i32) -> Menu {
        Menu { items, right, top, width: 320, ..Menu::default() }
    }

    /// The menu of the menu bar's title `name`, dropping from under the title's place `title`
    /// (its top-left corner at the title's bottom-left), as wide as its rows need.
    pub fn from_bar(items: Vec<MenuItem>, name: &str, title: Rect) -> Menu {
        let widest = items
            .iter()
            .map(|i| (letters(&i.words) * 8).max(letters(&i.detail) * 7 + 20) + if i.keys.is_empty() { 0 } else { caps_w(&i.keys) + 24 } + if i.sample.is_empty() { 0 } else { letters(&i.sample) * 8 + 24 } + i.picture.as_ref().map_or(0, |p| p.w as i32))
            .max()
            .unwrap_or(0);
        // a grid is as wide as its squares and room round them
        let grid_w = items.iter().filter(|i| i.grid.0 > 0).map(|i| i.grid.0 as i32 * GRID + 28).max().unwrap_or(0);
        // a row of cards is as wide as its cards
        let cards_w = items.iter().filter(|i| !i.cards.is_empty()).map(|i| i.cards.len() as i32 * (i.card_size().0 + CARD_GAP) + 24).max().unwrap_or(0);
        let width = (widest + 72).clamp(200, 360).max(grid_w).max(cards_w);
        Menu { items, right: title.x - 4 + width, top: title.bottom() + 4, width, from: name.into(), ..Menu::default() }
    }

    /// The menu of a top bar's title `name` (Phai Desktop's ไผ่), hanging from the title's place
    /// `title` with no gap, its left at the title's, `width` wide: the title's place and the paper
    /// are drawn as one sheet ([`Menu::tab`]). It lies in `room` (the screen under the bar), not in
    /// the bar's own form.
    pub fn hanging(items: Vec<MenuItem>, name: &str, title: Rect, width: i32, room: Rect) -> Menu {
        Menu { items, right: title.x + width, top: title.bottom(), width, from: name.into(), tab: Some(title), room: Some(room), ..Menu::default() }
    }

    /// Where the side menu of the row [`Menu::sub_open`] lies, and its rows' places: against the
    /// paper's right edge (its left when the room ends), its first row level with its row, kept in
    /// the room. None when no side menu is open.
    pub fn sub_frame(&self, area: Rect) -> Option<(Rect, Vec<Rect>)> {
        let i = self.sub_open?;
        let f = self.frame(area);
        let (_, item, r) = self.placed(&f).find(|(k, _, _)| *k == i)?;
        if item.sub.is_empty() || r.bottom() <= f.view.y || r.y >= f.view.bottom() {
            return None;
        }
        let room = self.room.unwrap_or(area);
        let rows = (row(), head());
        let h = item.sub.iter().map(|s| s.tall(rows)).sum::<i32>() + PAD * 2;
        let widest = item.sub.iter().map(|s| letters(&s.words) * 8).max().unwrap_or(0);
        // a row of pictures (a palette's squares) as wide as they need, as the menu itself is
        let cards = item.sub.iter().filter(|s| !s.cards.is_empty()).map(|s| s.cards.len() as i32 * (s.card_size().0 + CARD_GAP) + 24).max().unwrap_or(0);
        let w = (widest + 48).clamp(200, 360).max(cards).min(room.w.max(0));
        let x = if f.paper.right() - 1 + w <= room.right() { f.paper.right() - 1 } else { (f.paper.x + 1 - w).max(room.x) };
        let y = (r.y - PAD).min(room.bottom() - h).max(room.y);
        let mut at = y + PAD;
        let places = item
            .sub
            .iter()
            .map(|s| {
                let p = Rect::new(x + 6, at, (w - 12).max(0), s.tall(rows));
                at += p.h;
                p
            })
            .collect();
        Some((Rect::new(x, y, w, h), places))
    }

    /// The pointer at (x, y): on a row with a side menu ([`MenuItem::sub`]) it opens it; it stays
    /// open while the pointer is on that row, in it, or on its way to it: over the paper's edge between them, or
    /// straight across other rows. It closes when the pointer goes to another row or off both. True when one opened
    /// or closed (draw again). [`Menu::rest`] asks it too.
    pub fn point(&mut self, area: Rect, x: i32, y: i32) -> bool {
        self.point_at(area, x, y, std::time::Instant::now())
    }

    fn point_at(&mut self, area: Rect, x: i32, y: i32, now: std::time::Instant) -> bool {
        let was = self.aim.at.replace((x, y));
        let moved = was != Some((x, y));
        if self.aim.keys {
            if !moved || was.is_none() {
                return false;
            }
            // the pointer is used again: it has the menu
            self.aim.keys = false;
            self.sub_lit = None;
        }
        let side = self.sub_frame(area).map(|(p, _)| p);
        if side.is_some_and(|p| p.contains(x, y)) {
            self.aim.near = None;
            return false;
        }
        let f = self.frame(area);
        let under = if f.view.contains(x, y) { self.shown(&f).find(|(_, _, r)| r.contains(x, y)).map(|(i, it, _)| (i, !it.sub.is_empty() && !it.off)) } else { None };
        if let (Some(p), Some(open)) = (side, self.sub_open) {
            if under.is_some_and(|u| u.0 == open) {
                self.aim.near = None;
                return false;
            }
            // the paper round the rows belongs to no row: between a row and its side menu lie 6 pixels of it, and a pointer
            // that crossed them lost the menu it went to (the owner, 2027-01-01: "ด้านขวามันหายไป")
            if under.is_none() && f.paper.contains(x, y) {
                return false;
            }
            if moved && was.is_some_and(|w| toward(w, p, x, y)) {
                self.aim.near = Some(now);
            }
            if self.aim.near.is_some_and(|t| now.saturating_duration_since(t) < AIM) {
                return false;
            }
        }
        self.aim.near = None;
        let on = under.filter(|u| u.1).map(|u| u.0);
        let changed = on != self.sub_open;
        (self.sub_open, self.sub_lit) = (on, None);
        changed
    }

    /// Where the menu lies in a window `area`, kept inside it: under its button when it fits,
    /// moved up when it does not; taller than the window, cut to the room it has (from its button
    /// to the window's bottom when that is half the window or more, else the whole window's
    /// height) with small arrows at its top and bottom, and its rows scrolled.
    pub fn frame(&self, area: Rect) -> MenuFrame {
        let area = self.room.unwrap_or(area);
        let rows = (row(), head());
        let content: i32 = self.items.iter().map(|i| i.tall(rows)).sum();
        let full = content + PAD * 2;
        let w = self.width.min(area.w).max(0);
        let x = (self.right - w).clamp(area.x, (area.right() - w).max(area.x));
        let room = area.h.max(0);
        let (y, h) = if self.top + full <= area.bottom() {
            (self.top, full)
        } else if let Some(t) = self.above.filter(|t| t - full - 2 >= area.y && t - 2 <= area.bottom()) {
            (t - 2 - full, full)
        } else if full <= room {
            (area.bottom() - full, full)
        } else {
            let below = area.bottom() - self.top;
            let y = if self.top >= area.y && below * 2 >= room { self.top } else { area.y };
            (y, (area.bottom() - y).max(0))
        };
        let paper = Rect::new(x, y, w, h);
        let inner = (w - 12).max(0);
        if full <= h {
            return MenuFrame { paper, view: Rect::new(x + 6, y + PAD, inner, content), up: None, down: None, content, scroll: 0 };
        }
        // a window too small for even the arrows: they share what there is, no row shows
        let a = arrow().min(((h - 8) / 2).max(0));
        let up = Rect::new(x + 6, y + 4, inner, a);
        let down = Rect::new(x + 6, y + h - 4 - a, inner, a);
        let view = Rect::new(x + 6, up.bottom(), inner, (down.y - up.bottom()).max(0));
        let scroll = self.scroll.clamp(0, (content - view.h).max(0));
        MenuFrame { paper, view, up: Some(up), down: Some(down), content, scroll }
    }

    /// Each row's index, item and place in frame `f` (scrolled), from the first.
    fn placed<'a>(&'a self, f: &MenuFrame) -> impl Iterator<Item = (usize, &'a MenuItem, Rect)> + 'a {
        let rows = (row(), head());
        let (x, w) = (f.view.x, f.view.w);
        let mut at = f.view.y - f.scroll;
        self.items.iter().enumerate().map(move |(i, it)| {
            let h = it.tall(rows);
            let r = Rect::new(x, at, w, h);
            at += h;
            (i, it, r)
        })
    }

    /// Only the rows in view (whole or in part): the walk stops at the view's bottom.
    fn shown<'a>(&'a self, f: &MenuFrame) -> impl Iterator<Item = (usize, &'a MenuItem, Rect)> + 'a {
        let (top, bottom) = (f.view.y, f.view.bottom());
        self.placed(f).skip_while(move |(_, _, r)| r.bottom() <= top).take_while(move |(_, _, r)| r.y < bottom)
    }

    /// The menu's paper and each row's place in a window `area` (kept inside it; a row scrolled
    /// out of view lies outside the view, [`Menu::frame`]).
    pub fn places(&self, area: Rect) -> (Rect, Vec<Rect>) {
        let f = self.frame(area);
        (f.paper, self.placed(&f).map(|(_, _, r)| r).collect())
    }

    /// Where the small buttons of a row are, right to left from its end.
    /// Each is wide enough for its words (`English` wider than `−`), at least 42 px.
    pub fn part_rects(row: Rect, parts: &[(String, String)]) -> Vec<Rect> {
        let widths: Vec<i32> = parts.iter().map(|(_, w)| part_w(w)).collect();
        let mut x = row.right() - 8 - widths.iter().sum::<i32>();
        widths
            .iter()
            .map(|w| {
                let r = Rect::new(x, row.y + 3, w - 2, row.h - 6);
                x += w;
                r
            })
            .collect()
    }

    /// The arrow at (x, y), if the menu scrolls: -1 the top one, 1 the bottom one.
    fn arrow_at(f: &MenuFrame, x: i32, y: i32) -> Option<i32> {
        if f.up.is_some_and(|r| r.contains(x, y)) {
            Some(-1)
        } else if f.down.is_some_and(|r| r.contains(x, y)) {
            Some(1)
        } else {
            None
        }
    }

    /// What is at (x, y): a row, one of its buttons, the menu itself, or outside it. A heading,
    /// a line, an arrow or a row scrolled out of view is the menu itself.
    pub fn hit(&self, area: Rect, x: i32, y: i32) -> MenuHit {
        // the side menu open, over the paper's edge
        if let (Some(i), Some((paper, places))) = (self.sub_open, self.sub_frame(area)) {
            if paper.contains(x, y) {
                return match self.items[i].sub.iter().zip(places).find(|(_, r)| r.contains(x, y)) {
                    // a row of pictures in it: the one under the pointer
                    Some((s, r)) if !s.cards.is_empty() => match s.cards.iter().zip(s.card_rects(r)).find(|(_, cr)| cr.contains(x, y)) {
                        Some((c, _)) => MenuHit::Item(c.id.clone()),
                        None => MenuHit::Inside,
                    },
                    Some((s, _)) if s.choosable() => MenuHit::Item(s.id.clone()),
                    _ => MenuHit::Inside,
                };
            }
        }
        let f = self.frame(area);
        if !f.paper.contains(x, y) {
            return MenuHit::Outside;
        }
        if !f.view.contains(x, y) {
            return MenuHit::Inside;
        }
        let Some((_, item, r)) = self.shown(&f).find(|(_, _, r)| r.contains(x, y)) else { return MenuHit::Inside };
        if item.is_line() || item.heading {
            return MenuHit::Inside;
        }
        if item.grid.0 > 0 {
            return match grid_square(item, r, x, y) {
                Some((c, rw)) => MenuHit::Item(format!("{}:{}x{}", item.id, c + 1, rw + 1)),
                None => MenuHit::Inside,
            };
        }
        if !item.cards.is_empty() {
            return match item.cards.iter().zip(item.card_rects(r)).find(|(_, cr)| cr.contains(x, y)) {
                Some((c, _)) => MenuHit::Item(c.id.clone()),
                None => MenuHit::Inside,
            };
        }
        if !item.parts.is_empty() {
            for ((id, _), pr) in item.parts.iter().zip(Menu::part_rects(r, &item.parts)) {
                if pr.contains(x, y) && !id.is_empty() {
                    return MenuHit::Part(id.clone());
                }
            }
            return MenuHit::Inside;
        }
        // a row with a side menu chooses nothing: its side menu is what it opens
        if item.off || !item.sub.is_empty() {
            return MenuHit::Inside;
        }
        if item.stays {
            return MenuHit::Part(item.id.clone());
        }
        MenuHit::Item(item.id.clone())
    }

    /// The spring to light for the pointer at (x, y): `menu#<id>` of what a click there would
    /// choose; `menu#^up` and `menu#^down` on the arrows of a menu that scrolls.
    pub fn hover_key(&self, area: Rect, x: i32, y: i32) -> Option<String> {
        // a grid's square under the pointer (asked every frame, so it follows the pointer)
        let f = self.frame(area);
        let square = if f.view.contains(x, y) { self.shown(&f).find(|(_, _, r)| r.contains(x, y)).and_then(|(_, item, r)| grid_square(item, r, x, y)) } else { None };
        self.grid_at.set(square);
        match Menu::arrow_at(&self.frame(area), x, y) {
            Some(-1) => return Some("menu#^up".into()),
            Some(_) => return Some("menu#^down".into()),
            None => {}
        }
        match self.hit(area, x, y) {
            MenuHit::Item(id) | MenuHit::Part(id) => Some(format!("menu#{id}")),
            // a row with a side menu lights as its side menu opens
            MenuHit::Inside if f.view.contains(x, y) && !self.sub_frame(area).is_some_and(|(p, _)| p.contains(x, y)) => self.shown(&f).find(|(_, it, r)| r.contains(x, y) && !it.sub.is_empty() && !it.off && !it.id.is_empty()).map(|(_, it, _)| format!("menu#{}", it.id)),
            _ => None,
        }
    }

    /// A click at (x, y), as [`Menu::hit`] says, and on an arrow its rows scroll by one.
    pub fn press(&mut self, area: Rect, x: i32, y: i32) -> MenuHit {
        if let Some(d) = Menu::arrow_at(&self.frame(area), x, y) {
            self.scroll_by(area, d * row());
            return MenuHit::Inside;
        }
        self.hit(area, x, y)
    }

    /// The pointer resting at (x, y) for `dt` seconds: on an arrow the rows go by (15 a second,
    /// a pixel at the least each time). True when they moved (draw again). Called each frame.
    pub fn rest(&mut self, area: Rect, x: i32, y: i32, dt: f32) -> bool {
        // a side menu opens or closes as the pointer comes and goes
        if self.point(area, x, y) {
            return true;
        }
        let Some(d) = Menu::arrow_at(&self.frame(area), x, y) else { return false };
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        let px = (row() as f32 * REST_ROWS * dt).round().max(1.0) as i32;
        self.scroll_by(area, d * px)
    }

    /// The rows scrolled by `px` (down positive), kept within reach. True when they moved.
    pub fn scroll_by(&mut self, area: Rect, px: i32) -> bool {
        let f = self.frame(area);
        let to = f.scroll.saturating_add(px).clamp(0, f.max_scroll());
        self.scroll = to;
        to != f.scroll
    }

    /// The wheel at (x, y), `notches` down: on the menu its rows scroll, three a notch, and the
    /// wheel is the menu's (true) even at an end; elsewhere it is not (false).
    pub fn wheel(&mut self, area: Rect, x: i32, y: i32, notches: i32) -> bool {
        if !self.frame(area).paper.contains(x, y) {
            return false;
        }
        self.scroll_by(area, notches.clamp(-1000, 1000) * WHEEL_ROWS * row());
        true
    }

    /// Row `i` lit (as by the keys) and scrolled into view; the first row to choose shows the
    /// headings above it too. Nothing when there is no such row.
    pub fn light(&mut self, area: Rect, i: usize) {
        let Some(item) = self.items.get(i) else { return };
        self.lit = Some(i);
        let rows = (row(), head());
        let h = item.tall(rows);
        let top: i32 = self.items[..i].iter().map(|it| it.tall(rows)).sum();
        let f = self.frame(area);
        let mut s = f.scroll;
        if top + h <= f.view.h && !self.items[..i].iter().any(MenuItem::choosable) {
            s = 0;
        } else if top < s || f.view.h < h {
            s = top;
        } else if top + h > s + f.view.h {
            s = top + h - f.view.h;
        }
        self.scroll = s.clamp(0, f.max_scroll());
    }

    /// A key on the open menu: ↑ ↓ the row before or after (round from the ends, headings and
    /// lines passed by), PageUp PageDown a view's worth, Home End the first and the last, each
    /// kept in view; Enter chooses the lit row (`Item`). → or Enter on a row with a side menu goes into it, where the same
    /// keys move; ← comes back to its row. Else `Inside`.
    pub fn key(&mut self, area: Rect, k: MenuKey) -> MenuHit {
        if let Some((i, j)) = self.sub_open.zip(self.sub_lit).filter(|&(i, _)| self.items.get(i).is_some_and(|it| !it.sub.is_empty())) {
            return self.side_key(i, j, k);
        }
        let n = self.items.len();
        let side = |i: usize| !self.items[i].sub.is_empty() && !self.items[i].off;
        let ok = |i: usize| self.items[i].choosable() || side(i);
        let Some(first) = (0..n).find(|&i| ok(i)) else {
            self.lit = None;
            return MenuHit::Inside;
        };
        let last = (0..n).rev().find(|&i| ok(i)).unwrap_or(first);
        let now = self.lit.filter(|&i| i < n && ok(i));
        let page = (self.frame(area).view.h / row()).max(1);
        // the row the pointer opened, when no key has lit one
        let at = now.or(self.sub_open.filter(|&i| i < n && side(i)));
        let to = match k {
            MenuKey::Right | MenuKey::Enter if at.is_some_and(side) => {
                self.sub_open = at;
                self.lit = at;
                self.aim.keys = true;
                self.sub_lit = at.and_then(|i| self.items[i].sub.iter().position(MenuItem::choosable));
                return MenuHit::Inside;
            }
            MenuKey::Right | MenuKey::Left => return MenuHit::Inside,
            MenuKey::Enter => {
                return now.map_or(MenuHit::Inside, |i| if self.items[i].stays { MenuHit::Part(self.items[i].id.clone()) } else { MenuHit::Item(self.items[i].id.clone()) });
            }
            MenuKey::Home => first,
            MenuKey::End => last,
            MenuKey::Down => now.and_then(|i| (i + 1..n).find(|&j| ok(j))).unwrap_or(first),
            MenuKey::Up => now.and_then(|i| (0..i).rev().find(|&j| ok(j))).unwrap_or(last),
            MenuKey::PageDown => match now {
                None => first,
                Some(i) => (i + 1..n).filter(|&j| ok(j)).take(page as usize).last().unwrap_or(i),
            },
            MenuKey::PageUp => match now {
                None => first,
                Some(i) => (0..i).rev().filter(|&j| ok(j)).take(page as usize).last().unwrap_or(i),
            },
        };
        if self.sub_open.is_some_and(|i| i != to) {
            self.sub_open = None;
        }
        self.aim.keys = true;
        self.light(area, to);
        MenuHit::Inside
    }

    /// A key in the side menu of row `i`, its row `j` lit.
    fn side_key(&mut self, i: usize, j: usize, k: MenuKey) -> MenuHit {
        let sub = &self.items[i].sub;
        let rows: Vec<usize> = (0..sub.len()).filter(|&s| sub[s].choosable()).collect();
        let Some(at) = rows.iter().position(|&s| s == j) else {
            self.sub_lit = rows.first().copied();
            return MenuHit::Inside;
        };
        let to = match k {
            MenuKey::Enter => return if sub[j].stays { MenuHit::Part(sub[j].id.clone()) } else { MenuHit::Item(sub[j].id.clone()) },
            MenuKey::Left => {
                (self.sub_open, self.sub_lit, self.lit, self.aim.keys) = (None, None, Some(i), true);
                return MenuHit::Inside;
            }
            MenuKey::Right => at,
            MenuKey::Home | MenuKey::PageUp => 0,
            MenuKey::End | MenuKey::PageDown => rows.len() - 1,
            MenuKey::Down => (at + 1) % rows.len(),
            MenuKey::Up => (at + rows.len() - 1) % rows.len(),
        };
        self.aim.keys = true;
        self.sub_lit = Some(rows[to]);
        MenuHit::Inside
    }
}

/// Words in a face (empty: the painter's own).
#[allow(clippy::too_many_arguments)]
fn say(p: &mut dyn Painter, face: &str, s: &str, size: f32, x: i32, base: i32, color: Rgb, bold: bool) -> f32 {
    if face.is_empty() {
        p.text(s, size, x, base, color, bold)
    } else {
        p.text_face(face, s, size, x, base, color, bold)
    }
}

/// How wide words are in a face (empty: the painter's own).
fn measure(p: &mut dyn Painter, face: &str, s: &str, size: f32) -> f32 {
    if face.is_empty() {
        p.width(s, size, false)
    } else {
        p.width_face(face, s, size, false)
    }
}

/// A small arrow of a menu that scrolls (`up` or down), lit under the pointer (`k`), quiet when
/// its end is reached (`can`: false).
fn draw_arrow(p: &mut dyn Painter, r: Rect, up: bool, can: bool, k: f32, t: &Theme) {
    if r.h <= 0 || r.w <= 0 {
        return;
    }
    if can && k > 0.01 {
        p.round(r, 6.0, &mut |_, _, _| t.lit((30.0 * k.min(1.2)) as u8));
    }
    let c = if can { t.text } else { t.dim };
    let color = rgba(c.0, c.1, c.2, if can { 220 } else { 70 });
    // a chevron of 5 rows, 9 px at its wide end, in the middle of the strip
    let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2 - 2);
    for i in 0..5.min(r.h) {
        let half = if up { i } else { 4 - i };
        p.fill(Rect::new(cx - half, cy + i, half * 2 + 1, 1), color);
    }
}

/// Draws an open menu over the window; `lit(id)` is how lit a row or button is (0 to 1), the row
/// the keys lit ([`Menu::lit`]) wholly. Only the rows in view are drawn.
pub fn draw(p: &mut dyn Painter, m: &Menu, area: Rect, t: &Theme, lit: &dyn Fn(&str) -> f32) {
    draw_look(p, m, area, t, lit, &MenuLook::default())
}

/// How a menu's paper and rows look, from the project's sheet (`menu { }` and `menu:hover { }`,
/// [`MenuLook::from_sheet`]): the look is CSS, the menu the same everywhere (the owner, 2026-12-06:
/// "css ต่างกัน แต่ properties และ method ไม่ต่างกัน"). Unsaid: Studio's own paper, rounded 10.
/// Phai Desktop's (Look 2): square, frosted, the bar's line round it, a band under the pointer
/// from edge to edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuLook {
    /// `border-radius`.
    pub radius: f32,
    /// `background` (opaque, or see-through over frost).
    pub paper: Option<u32>,
    /// `backdrop-filter: blur()`: frosted glass, as dark as the background's alpha (0 to 1).
    pub frost: Option<f32>,
    /// `border-color`: a line of 1 px round the paper in place of its faint rim.
    pub edge: Option<u32>,
    /// `menu:hover { background }`: the row under the pointer, a band from edge to edge.
    pub lit: Option<u32>,
    /// `color`, `icon-color` (the icons, dim when unsaid), `font-size`.
    pub text: Option<Rgb>,
    pub icon: Option<Rgb>,
    pub size: Option<f32>,
}

impl Default for MenuLook {
    fn default() -> MenuLook {
        MenuLook { radius: 10.0, paper: None, frost: None, edge: None, lit: None, text: None, icon: None, size: None }
    }
}

impl MenuLook {
    /// What the project's sheet says of `menu` (Phai OS's own sheet says nothing: Studio's paper).
    pub fn from_sheet(sheet: Option<&crate::sheet::Sheet>) -> MenuLook {
        let Some(sh) = sheet else { return MenuLook::default() };
        let q = |hover: bool| crate::sheet::Query { kind: "menu", classes: &[], id: None, state: crate::sheet::State { hover, ..Default::default() } };
        let (st, over) = (sh.style(&q(false)), sh.style(&q(true)));
        let col = |c: crate::sheet::Color| rgba(c.r, c.g, c.b, c.a);
        let frost = st.blur.filter(|b| *b > 0).map(|_| st.background.map(|c| c.a as f32 / 255.0).unwrap_or(0.5));
        let lit = over.background.filter(|b| Some(*b) != st.background).map(col);
        MenuLook {
            radius: st.border_radius.map(|r| r as f32).unwrap_or(10.0),
            paper: if frost.is_some() { None } else { st.background.map(col) },
            frost,
            edge: st.border_color.map(col),
            lit,
            text: st.color.map(|c| (c.r, c.g, c.b)),
            icon: st.icon_color.map(|c| (c.r, c.g, c.b)),
            size: st.font_size.filter(|s| *s > 0).map(|s| s as f32),
        }
    }
}

/// [`draw`] in a look of the sheet's ([`MenuLook`]).
pub fn draw_look(p: &mut dyn Painter, m: &Menu, area: Rect, t: &Theme, lit: &dyn Fn(&str) -> f32, look: &MenuLook) {
    let f = m.frame(area);
    let paper = f.paper;
    let mut tt = *t;
    if let Some(c) = look.text {
        tt.text = c;
    }
    let t = &tt;
    sheet(p, paper, t, look);
    // hanging from its title: the title's place and the paper one sheet, no line between them (the
    // title's words are drawn again over it by the form: `draw_over`)
    if let Some(tab) = m.tab {
        let joined = Rect::new(tab.x, tab.y, tab.w, (paper.y - tab.y + 1).max(0));
        match look.frost {
            Some(dark) => p.frost(joined, 0.0, dark),
            None => p.fill(joined, look.paper.unwrap_or(Theme::solid(t.menu))),
        }
        if let Some(e) = look.edge {
            p.fill(Rect::new(joined.x, joined.y, 1, joined.h), e);
            p.fill(Rect::new(joined.right() - 1, joined.y, 1, joined.h), e);
        }
    }
    let scrolls = f.up.is_some();
    if scrolls {
        // a row half in view is cut at the arrows
        p.clip(Some(f.view));
    }
    let wx = words_x(&m.items);
    for (i, item, r) in m.shown(&f) {
        if item.grid.0 > 0 {
            draw_grid(p, item, r, t, m.grid_at.get());
            continue;
        }
        if !item.cards.is_empty() {
            draw_cards(p, item, r, t, lit);
            continue;
        }
        // a row with no id of its own (one that only opens a side menu) is lit by its place alone: by its id it
        // would light every other such row too
        let k = if item.id.is_empty() { 0.0 } else { lit(&item.id) }.max(if m.lit == Some(i) || m.sub_open == Some(i) { 1.0 } else { 0.0 });
        // the sheet's band under the pointer, from the paper's edge to edge
        if let (Some(band), false) = (look.lit, item.is_line() || item.heading || item.off || !item.parts.is_empty() || k <= 0.5) {
            p.fill(Rect::new(paper.x + 1, r.y, paper.w - 2, r.h), band);
        }
        draw_row(p, item, r, t, if look.lit.is_some() { 0.0 } else { k }, lit, look, wx);
    }
    if let (Some(up), Some(down)) = (f.up, f.down) {
        p.clip(None);
        draw_arrow(p, up, true, f.scroll > 0, lit("^up"), t);
        draw_arrow(p, down, false, f.scroll < f.max_scroll(), lit("^down"), t);
    }
    draw_card_tip(p, m, &f, m.room.unwrap_or(area), t, lit);
    // the side menu open, beside its row, on a sheet of its own
    if let (Some(i), Some((side, places))) = (m.sub_open, m.sub_frame(area)) {
        sheet(p, side, t, look);
        let wx = words_x(&m.items[i].sub);
        for (j, (s, r)) in m.items[i].sub.iter().zip(places).enumerate() {
            let k = lit(&s.id).max(if m.sub_lit == Some(j) { 1.0 } else { 0.0 });
            if let (Some(band), false) = (look.lit, s.is_line() || s.heading || s.off || k <= 0.5) {
                p.fill(Rect::new(side.x + 1, r.y, side.w - 2, r.h), band);
            }
            draw_row(p, s, r, t, if look.lit.is_some() { 0.0 } else { k }, lit, look, wx);
        }
    }
}

/// Where a menu's words start: past the icons' column when a row of it has an icon (or a colour square), else
/// near the edge (Word's เปลี่ยนตัวพิมพ์: no empty column, the words not floating).
fn words_x(items: &[MenuItem]) -> i32 {
    if items.iter().any(|i| !i.icon.is_empty() || i.is("swatch")) {
        42
    } else {
        14
    }
}

/// A menu's paper at `paper` in its sheet's look: frosted (a blurred shadow, the glass) or a soft
/// shadow and the paper with its rim; its line round it when the sheet gives one.
fn sheet(p: &mut dyn Painter, paper: Rect, t: &Theme, look: &MenuLook) {
    if let Some(dark) = look.frost {
        p.shadow(paper, look.radius);
        p.frost(paper, look.radius, dark);
    } else {
        for (g, a) in [(6, 10u8), (4, 16), (2, 24)] {
            let s = Rect::new(paper.x - g, paper.y - g + 3, paper.w + 2 * g, paper.h + 2 * g);
            p.round(s, look.radius + 2.0 + g as f32, &mut |_, _, _| rgba(0, 0, 0, a));
        }
        let (bg, rim) = (look.paper.unwrap_or(Theme::solid(t.menu)), rgba(t.rim.0, t.rim.1, t.rim.2, 60));
        let rim = if look.edge.is_some() { bg } else { rim };
        p.round(paper, look.radius, &mut |_, _, d| if d > -1.2 { rim } else { bg });
    }
    if let Some(e) = look.edge {
        if look.radius <= 0.5 {
            for l in [Rect::new(paper.x, paper.y, paper.w, 1), Rect::new(paper.x, paper.bottom() - 1, paper.w, 1), Rect::new(paper.x, paper.y, 1, paper.h), Rect::new(paper.right() - 1, paper.y, 1, paper.h)] {
                p.fill(l, e);
            }
        } else {
            p.round(paper, look.radius, &mut |_, _, d| if d > -1.2 { e } else { 0 });
        }
    }
}

/// Where a grid's squares start in its row `r`: its words' band on top, the squares under it.
fn grid_origin(r: Rect) -> (i32, i32) {
    (r.x + 8, r.y + row())
}

/// The square (column, row) of grid row `item` (at `r`) that (x, y) is over, none between squares
/// and off them.
fn grid_square(item: &MenuItem, r: Rect, x: i32, y: i32) -> Option<(u8, u8)> {
    if item.grid.0 == 0 {
        return None;
    }
    let (gx, gy) = grid_origin(r);
    let (dx, dy) = (x - gx, y - gy);
    if dx < 0 || dy < 0 {
        return None;
    }
    let (c, rw) = (dx / GRID, dy / GRID);
    // the gap after each square belongs to it, so the pointer crossing the grid never drops out
    (c < item.grid.0 as i32 && rw < item.grid.1 as i32).then_some((c as u8, rw as u8))
}

/// A grid row: its words (the size under the pointer while it is over the squares), the squares
/// from the top left to the pointer lit.
fn draw_grid(p: &mut dyn Painter, item: &MenuItem, r: Rect, t: &Theme, at: Option<(u8, u8)>) {
    let size = crate::desktop::or_own(13.0);
    let head = row();
    let base = r.y + (head as f32 / 2.0 + size * 0.42).round() as i32;
    let words = match at {
        Some((c, rw)) if item.sample.is_empty() => format!("{}x{}", c + 1, rw + 1),
        Some((c, rw)) => format!("{} {}x{}", item.sample, c + 1, rw + 1),
        None => item.words.clone(),
    };
    let words = fit(p, &words, size, false, (r.w - 24) as f32);
    p.text(&words, size, r.x + 12, base, t.text, false);
    let (gx, gy) = grid_origin(r);
    let a = t.accent;
    for rw in 0..item.grid.1 as i32 {
        for c in 0..item.grid.0 as i32 {
            let on = at.is_some_and(|(hc, hr)| c <= hc as i32 && rw <= hr as i32);
            let sq = Rect::new(gx + c * GRID + 1, gy + rw * GRID + 1, GRID - 2, GRID - 2);
            let (fill, rim) = if on { (rgba(a.0, a.1, a.2, 70), rgba(a.0, a.1, a.2, 255)) } else { (rgba(t.dim.0, t.dim.1, t.dim.2, 14), rgba(t.dim.0, t.dim.1, t.dim.2, 90)) };
            p.round(sq, 3.5, &mut |_, _, d| if d > -1.2 { rim } else { fill });
        }
    }
}

/// A row of picture cards: each picture on white in a thin rim, the one under the pointer lit, the
/// one in force ringed in the accent. A row of `icons`: each picture a mask in the theme's words
/// colour on the menu's own paper, the one under the pointer lit as a row is.
fn draw_cards(p: &mut dyn Painter, item: &MenuItem, r: Rect, t: &Theme, lit: &dyn Fn(&str) -> f32) {
    let a = t.accent;
    if item.is("swatches") {
        draw_swatches(p, item, r, t, lit);
        return;
    }
    if item.is("icons") {
        for (c, cr) in item.cards.iter().zip(item.card_rects(r)) {
            let k = lit(&c.id);
            if k > 0.01 {
                p.round(cr, 4.0, &mut |_, _, _| t.lit((40.0 * k.min(1.2)) as u8));
            }
            if c.chosen {
                p.round(cr, 4.0, &mut |_, _, d| if d > -1.6 { rgba(a.0, a.1, a.2, 255) } else { 0 });
            }
            let pic = &c.picture;
            if pic.w == 0 || pic.h == 0 || pic.rgba.len() < pic.w * pic.h * 4 {
                continue;
            }
            let ink: Vec<u8> = pic.rgba.chunks_exact(4).flat_map(|px| [t.text.0, t.text.1, t.text.2, px[3]]).collect();
            let (pw, ph) = if item.is("x2") { ((pic.w as i32 + 1) / 2, (pic.h as i32 + 1) / 2) } else { (pic.w as i32, pic.h as i32) };
            p.image(&ink, pic.w, pic.h, Rect::new(cr.x + (cr.w - pw) / 2, cr.y + (cr.h - ph) / 2, pw, ph));
        }
        return;
    }
    for (c, cr) in item.cards.iter().zip(item.card_rects(r)) {
        let k = lit(&c.id);
        let rim = if c.chosen {
            rgba(a.0, a.1, a.2, 255)
        } else if k > 0.01 {
            rgba(a.0, a.1, a.2, (90.0 + 160.0 * k.min(1.0)) as u8)
        } else {
            rgba(t.dim.0, t.dim.1, t.dim.2, 50)
        };
        let width = if c.chosen || k > 0.5 { -2.2 } else { -1.2 };
        // a row of class `named`: the card above, its name under it (one line, cut to fit)
        let named = item.is("named");
        let frame = if named { Rect::new(cr.x, cr.y, cr.w, cr.h - NAME_H) } else { cr };
        p.round(frame, 3.0, &mut |_, _, d| if d > width { rim } else { rgba(255, 255, 255, 255) });
        let pic = &c.picture;
        let (pw, ph) = (pic.w as i32, pic.h as i32);
        p.image(&pic.rgba, pic.w, pic.h, Rect::new(frame.x + (frame.w - pw) / 2, frame.y + (frame.h - ph) / 2, pw, ph));
        if named {
            let size = 11.0;
            let s = crate::fit(p, &c.words, size, false, (cr.w - 2) as f32);
            let w = p.width(&s, size, false) as i32;
            p.text(&s, size, cr.x + (cr.w - w) / 2, cr.bottom() - 4, if c.chosen { t.text } else { t.dim }, false);
        }
    }
}

/// A row of colour squares (class `swatches`): each a square of its colour with soft corners, a
/// pale one (white, light grey) edged so it is seen on the paper; the one under the pointer ringed
/// in the words' colour, the one in force in the accent, a ring of paper between.
fn draw_swatches(p: &mut dyn Painter, item: &MenuItem, r: Rect, t: &Theme, lit: &dyn Fn(&str) -> f32) {
    let a = t.accent;
    for (c, cr) in item.cards.iter().zip(item.card_rects(r)) {
        let k = lit(&c.id).min(1.0);
        if c.chosen {
            p.round(cr, 5.0, &mut |_, _, d| if d > -2.0 { rgba(a.0, a.1, a.2, 255) } else { 0 });
        } else if k > 0.01 {
            p.round(cr, 5.0, &mut |_, _, d| if d > -1.6 { rgba(t.text.0, t.text.1, t.text.2, (200.0 * k) as u8) } else { 0 });
        }
        let (cr_r, cg, cb) = c.colour();
        let sq = Rect::new(cr.x + SWATCH_PAD, cr.y + SWATCH_PAD, cr.w - 2 * SWATCH_PAD, cr.h - 2 * SWATCH_PAD);
        let pale = (cr_r as u32 * 3 + cg as u32 * 6 + cb as u32) / 10 > 225;
        let fill = rgba(cr_r, cg, cb, 255);
        let rim = rgba(t.dim.0, t.dim.1, t.dim.2, 110);
        p.round(sq, 3.0, &mut |_, _, d| if pale && d > -1.0 { rim } else { fill });
    }
}

/// The words of the card under the pointer (the one lit most, past half), in a tip under it, or
/// over it where the window (`area`) ends; kept inside the window. Nothing when no card is lit.
fn draw_card_tip(p: &mut dyn Painter, m: &Menu, f: &MenuFrame, area: Rect, t: &Theme, lit: &dyn Fn(&str) -> f32) {
    let mut best: Option<(f32, &Card, Rect)> = None;
    for (_, item, r) in m.shown(f) {
        if item.cards.is_empty() {
            continue;
        }
        for (c, cr) in item.cards.iter().zip(item.card_rects(r)) {
            let k = lit(&c.id);
            if k > 0.5 && !c.words.trim().is_empty() && cr.bottom() > f.view.y && cr.y < f.view.bottom() && best.as_ref().is_none_or(|b| k > b.0) {
                best = Some((k, c, cr));
            }
        }
    }
    let Some((_, c, cr)) = best else { return };
    draw_tip(p, &c.words, cr, area, t);
}

/// Words in a small tip under the place `near` (a card pointed at, a link in a show: PowerPoint's ScreenTip), or over
/// it where the window (`area`) ends; kept inside the window, cut short past 480 px. Nothing for no words.
pub fn draw_tip(p: &mut dyn Painter, words: &str, near: Rect, area: Rect, t: &Theme) {
    let words = words.trim();
    if words.is_empty() {
        return;
    }
    // lines (a ribbon command's ScreenTip: its name, bold, then its keys and what it does)
    if words.contains('\n') {
        return draw_tip_lines(p, words, near, area, t);
    }
    let cr = near;
    let size = crate::desktop::or_own(11.0);
    let room = (area.w - 8).clamp(0, 480);
    let words = fit(p, words, size, false, (room - 14).max(0) as f32);
    let w = ((p.width(&words, size, false).ceil() as i32) + 14).min(room);
    let h = (size * 2.0).round() as i32;
    let x = (cr.x + cr.w / 2 - w / 2).clamp(area.x + 4, (area.right() - 4 - w).max(area.x + 4));
    let y = if cr.bottom() + 4 + h <= area.bottom() - 2 { cr.bottom() + 4 } else { (cr.y - 4 - h).max(area.y) };
    let tip = Rect::new(x, y, w, h);
    p.round(tip.grow(1), 5.0, &mut |_, _, _| rgba(0, 0, 0, 40));
    let (bg, rim) = (Theme::solid(t.menu), rgba(t.dim.0, t.dim.1, t.dim.2, 90));
    p.round(tip, 4.0, &mut |_, _, d| if d > -1.0 { rim } else { bg });
    let base = y + (h as f32 / 2.0 + size * 0.42).round() as i32;
    p.text(&words, size, x + 7, base, t.text, false);
}

/// A tip of several lines under `near`: the first bold (a command's name), the rest as they are, each cut to the
/// room (at most 360 px wide), kept inside the window.
fn draw_tip_lines(p: &mut dyn Painter, words: &str, near: Rect, area: Rect, t: &Theme) {
    let size = crate::desktop::or_own(11.0);
    let room = (area.w - 8).clamp(0, 360);
    let lines: Vec<(String, bool)> = words.lines().map(str::trim).filter(|l| !l.is_empty()).enumerate().map(|(i, l)| (fit(p, l, size, i == 0, (room - 16).max(0) as f32), i == 0)).collect();
    let w = (lines.iter().map(|(l, b)| p.width(l, size, *b).ceil() as i32).max().unwrap_or(0) + 16).min(room);
    let lh = (size * 1.5).round() as i32;
    let h = lh * lines.len() as i32 + 10;
    let x = near.x.clamp(area.x + 4, (area.right() - 4 - w).max(area.x + 4));
    let y = if near.bottom() + 4 + h <= area.bottom() - 2 { near.bottom() + 4 } else { (near.y - 4 - h).max(area.y) };
    let tip = Rect::new(x, y, w, h);
    p.round(tip.grow(1), 5.0, &mut |_, _, _| rgba(0, 0, 0, 40));
    let (bg, rim) = (Theme::solid(t.menu), rgba(t.dim.0, t.dim.1, t.dim.2, 90));
    p.round(tip, 4.0, &mut |_, _, d| if d > -1.0 { rim } else { bg });
    for (i, (l, bold)) in lines.iter().enumerate() {
        let base = y + 5 + lh * i as i32 + (lh as f32 / 2.0 + size * 0.42).round() as i32;
        p.text(l, size, x + 8, base, if *bold || i == 0 { t.text } else { t.dim }, *bold);
    }
}

/// One row of a menu at `r`, lit by `k` (0 to 1).
#[allow(clippy::too_many_arguments)]
fn draw_row(p: &mut dyn Painter, item: &MenuItem, r: Rect, t: &Theme, k: f32, lit: &dyn Fn(&str) -> f32, look: &MenuLook, wx: i32) {
    if item.is_line() {
        p.fill(Rect::new(r.x + 8, r.y + r.h / 2, r.w - 16, 1), rgba(t.dim.0, t.dim.1, t.dim.2, 60));
        return;
    }
    if item.heading {
        // a faint band with small bold dim words (Word's ฟอนต์ของธีม)
        p.fill(Rect::new(r.x, r.y + 1, r.w, (r.h - 2).max(0)), rgba(t.dim.0, t.dim.1, t.dim.2, 18));
        let size = crate::desktop::or_own(11.0);
        let base = r.y + (r.h as f32 / 2.0 + size * 0.42).round() as i32;
        let words = fit(p, &item.words, size, true, (r.w - 20) as f32);
        p.text(&words, size, r.x + 10, base, t.dim, true);
        return;
    }
    let size = crate::desktop::or_own(look.size.unwrap_or(13.0));
    let base = r.y + (r.h as f32 / 2.0 + size * 0.42).round() as i32;
    if item.parts.is_empty() && !item.off && k > 0.01 {
        p.round(r, 8.0, &mut |_, _, _| t.lit((30.0 * k.min(1.2)) as u8));
    }
    if !item.detail.is_empty() || item.picture.is_some() {
        return draw_two_lines(p, item, r, t, size);
    }
    if item.is("swatch") {
        // class `swatch tile-red`: a small square of that colour where the icon goes (Outlook's categories)
        let c = crate::modern::tile_colour(&item.class);
        let off = item.off;
        p.round(Rect::new(r.x + 12, r.y + (r.h - 16) / 2, 16, 16), 4.0, &mut |_, _, _| crate::rgba(c.0, c.1, c.2, if off { 110 } else { 255 }));
    } else if !item.icon.is_empty() && item.is("tile") {
        // its icon white on a tile of its colour (class `tile tile-red`)
        crate::modern::tile(p, Rect::new(r.x + 8, r.y + (r.h - 22) / 2, 22, 22), &format!("{}-16", item.icon), crate::modern::tile_colour(&item.class));
    } else if !item.icon.is_empty() && item.is("colour") {
        // class `colour`: Studio's colour icon of that name (the ribbon's: a context menu's ผสานเซลล์, จัดกลุ่ม),
        // faded when the row is off; a name it does not have draws nothing, as a line icon's
        crate::ribbon::draw_icon(p, &item.icon, r.x + 12, r.y + (r.h - 16) / 2, 16, t.text, item.off);
    } else if !item.icon.is_empty() {
        let ic = if item.off { t.dim } else { look.icon.unwrap_or(t.dim) };
        p.icon(&format!("{}-16", item.icon), r.x + 12, r.y + (r.h - 16) / 2, ic);
    }
    // a row with a side menu: an arrow at its end, in place of keys
    let keys_w = if !item.sub.is_empty() {
        p.icon("forward-16", r.right() - 24, r.y + (r.h - 16) / 2, t.dim);
        26
    } else if item.keys.is_empty() {
        0
    } else {
        caps_w(&item.keys) + 14
    };
    let parts_w = item.parts.iter().map(|(_, w)| part_w(w)).sum::<i32>() + (if item.parts.is_empty() { 0 } else { 12 });
    // the choice in force: a dot of the accent at the row's end (its keys before it)
    let dot_w = if item.checked { 18 } else { 0 };
    if item.checked {
        let a = t.accent;
        p.round(Rect::new(r.right() - 16, r.y + r.h / 2 - 3, 6, 6), 3.0, &mut |_, _, _| rgba(a.0, a.1, a.2, 255));
    }
    // a sample at the row's end, in the row's face, never more than a third of the row
    let face = item.face.as_str();
    let sample = if item.sample.is_empty() { String::new() } else { fit_face(p, face, &item.sample, size, false, (r.w / 3) as f32) };
    let sample_w = if sample.is_empty() { 0 } else { measure(p, face, &sample, size) as i32 };
    let words = fit_face(p, face, &item.words, size, false, (r.w - wx - 2 - keys_w - parts_w - dot_w - if sample_w > 0 { sample_w + 12 } else { 0 }) as f32);
    say(p, face, &words, size, r.x + wx, base, if item.off { t.dim } else { t.text }, false);
    if sample_w > 0 {
        say(p, face, &sample, size, r.right() - 10 - dot_w - keys_w - sample_w, base, t.dim, false);
    }
    if keys_w > 0 && item.sub.is_empty() {
        // each key a small cap with a faint rim (Ctrl, Shift, N), right to left from the end
        let keys: Vec<&str> = item.keys.split('+').collect();
        let mut x = r.right() - 10 - dot_w - caps_w(&item.keys);
        let cap_h = 18;
        let cy = r.y + (r.h - cap_h) / 2;
        for k in keys {
            let cw = letters(k) * 6 + 10;
            let cap = Rect::new(x, cy, cw, cap_h);
            p.round(cap, 4.0, &mut |_, _, d| if d > -1.0 { rgba(t.dim.0, t.dim.1, t.dim.2, 90) } else { rgba(t.dim.0, t.dim.1, t.dim.2, 22) });
            let w = p.width(k, crate::desktop::or_own(11.0), false) as i32;
            p.text(k, crate::desktop::or_own(11.0), cap.x + (cw - w) / 2, cap.y + 13, t.dim, false);
            x += cw + 4;
        }
    }
    for ((id, words), pr) in item.parts.iter().zip(Menu::part_rects(r, &item.parts)) {
        if !id.is_empty() {
            let k = lit(id);
            p.round(pr, 8.0, &mut |_, _, d| if d > -1.2 { t.lit(50) } else { t.lit((14.0 + 30.0 * k.min(1.2)) as u8) });
        }
        if let Some(icon) = words.strip_prefix('@') {
            p.icon(&format!("{icon}-16"), pr.x + (pr.w - 16) / 2, pr.y + (pr.h - 16) / 2, t.text);
        } else {
            let w = p.width(words, size, false) as i32;
            p.text(words, size, pr.x + (pr.w - w) / 2, base, if id.is_empty() { t.dim } else { t.text }, false);
        }
    }
}

/// A row of two lines ([`MenuItem::detail`]): Studio's colour icon, its words, the second line dim
/// and smaller under them, the choice in force a dot at the end.
fn draw_two_lines(p: &mut dyn Painter, item: &MenuItem, r: Rect, t: &Theme, size: f32) {
    let mut icon = crate::desktop::room(32).min(r.h - 8).max(8);
    let mut x = r.x + 10;
    match &item.picture {
        Some(pic) if pic.w > 0 && pic.h > 0 && pic.rgba.len() >= pic.w * pic.h * 4 => {
            p.image(&pic.rgba, pic.w, pic.h, Rect::new(x, r.y + (r.h - pic.h as i32) / 2, pic.w as i32, pic.h as i32));
            icon = pic.w as i32;
        }
        _ if !item.icon.is_empty() => crate::ribbon::draw_icon(p, &item.icon, x, r.y + (r.h - icon) / 2, icon, t.text, item.off),
        _ => {}
    }
    x += icon + 12;
    let dot_w = if item.checked { 18 } else { 0 };
    if item.checked {
        let a = t.accent;
        p.round(Rect::new(r.right() - 16, r.y + r.h / 2 - 3, 6, 6), 3.0, &mut |_, _, _| rgba(a.0, a.1, a.2, 255));
    }
    let room = (r.right() - 10 - dot_w - x) as f32;
    let small = crate::desktop::or_own(11.5);
    let words = fit(p, &item.words, size, false, room);
    if item.detail.is_empty() {
        // a picture and words only: the words in the middle
        p.text(&words, size, x, r.y + (r.h as f32 / 2.0 + size * 0.42).round() as i32, if item.off { t.dim } else { t.text }, false);
        return;
    }
    p.text(&words, size, x, r.y + r.h / 2 - 3, if item.off { t.dim } else { t.text }, false);
    let detail = fit(p, &item.detail, small, false, room);
    p.text(&detail, small, x, r.y + r.h / 2 + (small * 1.15).round() as i32, t.dim, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The choice in force has its dot; a row that is off cannot be chosen.
    #[test]
    fn a_checked_row_and_one_that_is_off() {
        let m = Menu::new(vec![MenuItem::new("large", "ไอคอนใหญ่").checked(true), MenuItem::new("paste", "วาง").off(true)], 400, 0);
        let area = Rect::new(0, 0, 400, 300);
        let (_, rows) = m.places(area);
        assert_eq!(m.hit(area, rows[0].x + 20, rows[0].y + 5), MenuHit::Item("large".into()));
        assert_eq!(m.hit(area, rows[1].x + 20, rows[1].y + 5), MenuHit::Inside, "off: nothing chosen");
    }

    /// Rows of two lines (Word's print settings): twice as tall as a plain row, chosen as any row,
    /// the menu wide enough for the longer line, the words and the second line both written.
    #[test]
    fn rows_of_two_lines_are_tall_and_chosen_as_any() {
        let items = vec![
            MenuItem::new("pp_range=0", "พิมพ์ทุกหน้า").icon("print").detail("ทั้งเอกสาร").checked(true),
            MenuItem::new("pp_range=1", "พิมพ์หน้าปัจจุบัน").detail("เฉพาะหน้านี้ ที่เคอร์เซอร์อยู่ในหน้านี้ของเอกสาร"),
            MenuItem::new("plain", "แถวธรรมดา"),
        ];
        let m = Menu::from_bar(items, "", Rect::new(10, 10, 80, 30));
        assert!(m.width >= 34 * 7 + 20, "wide enough for the second line: {}", m.width);
        let area = Rect::new(0, 0, 800, 600);
        let (_, rows) = m.places(area);
        assert_eq!(rows[0].h, two());
        assert!(rows[0].h > rows[2].h * 3 / 2);
        assert_eq!(m.hit(area, rows[1].x + 30, rows[1].y + rows[1].h - 4), MenuHit::Item("pp_range=1".into()));
        #[derive(Default)]
        struct Said(Vec<String>);
        impl Painter for Said {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
                self.0.push(s.into());
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        }
        let mut p = Said::default();
        draw(&mut p, &m, area, &Theme::default(), &|_| 0.0);
        assert!(p.0.iter().any(|w| w == "พิมพ์ทุกหน้า") && p.0.iter().any(|w| w == "ทั้งเอกสาร"), "{:?}", p.0);
    }

    /// A grid of squares to choose a size on (Word's Insert Table): the pointer's square is found as
    /// the springs are asked for, a click sends the size, the squares are not for the keys, and a
    /// menu with one is as wide as its squares.
    #[test]
    fn rows_of_picture_cards_choose_by_the_card_and_set_the_menu_s_width() {
        let pic = Picture::new(56, 42, vec![200u8; 56 * 42 * 4]);
        let card = |id: &str| Card { id: id.into(), words: id.into(), picture: pic.clone(), chosen: id == "s:3" };
        let items = vec![
            MenuItem::heading("สีอ่อน"),
            MenuItem::cards((0..7).map(|k| card(&format!("s:{k}"))).collect()),
            MenuItem::cards((7..10).map(|k| card(&format!("s:{k}"))).collect()),
            MenuItem::line(),
            MenuItem::new("new_style", "สไตล์ตารางใหม่…"),
        ];
        let m = Menu::from_bar(items, "", Rect::new(100, 20, 80, 30));
        let area = Rect::new(0, 0, 1360, 800);
        assert!(m.width >= 7 * (56 + 8 + 4), "as wide as seven cards: {}", m.width);
        let (_, rows) = m.places(area);
        assert_eq!(rows[1].h, 42 + 8 + 4);
        let cards = m.items[1].card_rects(rows[1]);
        assert_eq!(cards.len(), 7);
        let c = cards[2];
        assert_eq!(m.hit(area, c.x + 5, c.y + 5), MenuHit::Item("s:2".into()));
        assert_eq!(m.hover_key(area, c.x + 5, c.y + 5).as_deref(), Some("menu#s:2"));
        // between two cards and past the last of a short row: nothing
        assert_eq!(m.hit(area, c.right() + 1, c.y + 5), MenuHit::Inside);
        let short = m.items[2].card_rects(rows[2]);
        assert_eq!(m.hit(area, short[2].right() + 30, short[2].y + 5), MenuHit::Inside);
        assert_eq!(m.hit(area, short[1].x + 3, short[1].y + 3), MenuHit::Item("s:8".into()));
        // the keys pass the cards by, to the row of words
        let mut k = m.clone();
        k.key(area, MenuKey::Down);
        assert_eq!(k.lit, Some(4));
        // drawn: a picture a card
        struct Pics(usize);
        impl Painter for Pics {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn image(&mut self, _: &[u8], w: usize, h: usize, d: Rect) {
                assert_eq!((w, h, d.w, d.h), (56, 42, 56, 42));
                self.0 += 1;
            }
        }
        let mut p = Pics(0);
        draw(&mut p, &m, area, &Theme::LIGHT, &|_| 0.0);
        assert_eq!(p.0, 10);
    }

    /// Word's colour menu (phai-office's เอกสารไผ่, 2026-12-12: "ทำหน้าตาให้มันทันสมัยกว่านี้ เช่น pallet สี"):
    /// rows of `swatches` are squares of their colours, as wide as ten of them; the `tints` rows lie
    /// closer (a column of one colour); a click on a square sends its id; its name is its tip.
    #[test]
    fn rows_of_colour_swatches_lie_as_word_s_palette() {
        let row = |from: u8, class: &str| MenuItem::cards((0..10).map(|k| Card::swatch(&format!("c:{}", from + k), &format!("สี {}", from + k), (k * 20, 0, 0), from + k == 13)).collect()).class(class);
        let items = vec![MenuItem::new("auto", "อัตโนมัติ"), MenuItem::heading("สีของธีม"), row(0, "swatches"), row(10, "swatches tints"), row(20, "swatches tints"), MenuItem::heading("สีมาตรฐาน"), row(30, "swatches")];
        let m = Menu::from_bar(items, "", Rect::new(100, 20, 80, 30));
        let area = Rect::new(0, 0, 1200, 800);
        assert!(m.width >= 10 * (SWATCH + 2 * SWATCH_PAD + CARD_GAP), "as wide as ten squares: {}", m.width);
        let (_, rows) = m.places(area);
        let (theme, tint1, tint2) = (m.items[2].card_rects(rows[2]), m.items[3].card_rects(rows[3]), m.items[4].card_rects(rows[4]));
        assert_eq!((theme[0].w, theme[0].h), (SWATCH + 2 * SWATCH_PAD, SWATCH + 2 * SWATCH_PAD));
        assert_eq!(tint2[0].y - tint1[0].y, SWATCH + 2 * SWATCH_PAD, "the tints touch, ring to ring");
        assert!(tint1[0].y - theme[0].y > tint2[0].y - tint1[0].y, "the theme's row stands apart");
        assert_eq!(m.hit(area, tint1[3].x + 10, tint1[3].y + 10), MenuHit::Item("c:13".into()));
        assert_eq!(m.items[3].cards[3].colour(), (60, 0, 0));
        assert!(m.items[3].cards[3].chosen);
        // drawn: the square in its colour, the one in force ringed in the accent
        struct Rounds(Vec<(Rect, u32, u32)>);
        impl Painter for Rounds {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, f: &mut dyn FnMut(i32, i32, f32) -> u32) {
                let (inside, edge) = (f(r.x + r.w / 2, r.y + r.h / 2, -6.0), f(r.x, r.y + r.h / 2, -0.5));
                self.0.push((r, inside, edge));
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        }
        let t = Theme::LIGHT;
        let mut p = Rounds(Vec::new());
        draw(&mut p, &m, area, &t, &|_| 0.0);
        let c = tint1[3];
        let sq = Rect::new(c.x + SWATCH_PAD, c.y + SWATCH_PAD, SWATCH, SWATCH);
        assert!(p.0.iter().any(|&(r, inside, _)| r == sq && inside == rgba(60, 0, 0, 255)), "its square in its colour");
        assert!(p.0.iter().any(|&(r, _, edge)| r == c && edge == rgba(t.accent.0, t.accent.1, t.accent.2, 255)), "ringed in the accent");
        // white is edged so it is seen on the paper
        let white = Menu::from_bar(vec![MenuItem::cards(vec![Card::swatch("w", "ขาว", (255, 255, 255), false)]).class("swatches")], "", Rect::new(100, 20, 80, 30));
        let mut p = Rounds(Vec::new());
        draw(&mut p, &white, area, &t, &|_| 0.0);
        assert!(p.0.iter().any(|&(r, inside, edge)| r.w == SWATCH && inside == rgba(255, 255, 255, 255) && edge != inside));
    }

    /// Word's shapes gallery (phai-office's ใบไผ่): rows of `icons x2` cards are their pictures at half
    /// size, masks in the theme's words colour with no paper, the card under the pointer says its
    /// name in a tip kept inside the menu; any row of cards says its card's words.
    #[test]
    fn a_gallery_of_icons_draws_masks_in_the_theme_s_colour_and_names_the_one_pointed_at() {
        // a 40 x 40 mask: an inked square in its middle
        let mut px = vec![0u8; 40 * 40 * 4];
        for y in 10..30 {
            for x in 10..30 {
                px[(y * 40 + x) * 4 + 3] = 255;
            }
        }
        let pic = Picture::new(40, 40, px);
        let card = |id: &str, words: &str| Card { id: id.into(), words: words.into(), picture: pic.clone(), chosen: false };
        let row = |from: usize| MenuItem::cards((from..from + 12).map(|k| card(&format!("shape:{k}"), &format!("รูปร่างที่ {k}"))).collect()).class("icons x2");
        let items = vec![MenuItem::heading("รูปร่างพื้นฐาน"), row(0), row(12), MenuItem::heading("ไม่มีชื่อ"), MenuItem::cards(vec![card("shape:x", "  ")]).class("icons x2")];
        let m = Menu::from_bar(items, "", Rect::new(100, 20, 80, 30));
        let area = Rect::new(0, 0, 1360, 800);
        let (paper, rows) = m.places(area);
        // 20 px shown and 4 round it: 28 a card, twelve and their gaps across
        assert_eq!(rows[1].h, 20 + 8 + 4);
        assert!(m.width >= 12 * (28 + 4), "{}", m.width);
        let cards = m.items[2].card_rects(rows[2]);
        assert_eq!((cards[0].w, cards[0].h), (28, 28));
        assert_eq!(m.hit(area, cards[5].x + 14, cards[5].y + 14), MenuHit::Item("shape:17".into()));
        #[derive(Default)]
        struct Seen {
            images: Vec<(Rect, (u8, u8, u8), usize)>,
            words: Vec<(String, i32, i32)>,
            white: usize,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
                if r.w < 60 && r.h < 60 && paint(r.x + r.w / 2, r.y + r.h / 2, -5.0) == rgba(255, 255, 255, 255) {
                    self.white += 1;
                }
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, y: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.words.push((s.into(), x, y));
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 6.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn image(&mut self, rgba: &[u8], w: usize, h: usize, d: Rect) {
                if w != 40 {
                    return;
                }
                let inked = rgba.chunks_exact(4).filter(|p| p[3] == 255).count();
                assert_eq!((w, h, d.w, d.h), (40, 40, 20, 20), "twice the pixels, shown at half");
                let mid = &rgba[(20 * 40 + 20) * 4..(20 * 40 + 20) * 4 + 4];
                self.images.push((d, (mid[0], mid[1], mid[2]), inked));
            }
        }
        for theme in [Theme::LIGHT, Theme::default()] {
            let mut p = Seen::default();
            draw(&mut p, &m, area, &theme, &|id| if id == "shape:17" { 1.0 } else { 0.0 });
            assert_eq!(p.images.len(), 25);
            assert!(p.images.iter().all(|(_, c, n)| *c == theme.text && *n == 400), "the mask's ink in the theme's words colour");
            assert_eq!(p.white, 0, "no paper of their own");
            let tip = p.words.iter().find(|w| w.0 == "รูปร่างที่ 17").expect("the card pointed at named");
            assert!(tip.2 > cards[5].bottom() && tip.1 >= paper.x && tip.1 < paper.right(), "under its card: {tip:?}");
            assert!(!p.words.iter().any(|w| w.0.starts_with("รูปร่างที่ ") && w.0 != "รูปร่างที่ 17"));
        }
        // nothing lit, or lit under half, or a card with no words: no tip
        for k in [0.0, 0.4] {
            let mut p = Seen::default();
            draw(&mut p, &m, area, &Theme::LIGHT, &|_| k);
            assert!(!p.words.iter().any(|w| w.0.starts_with("รูปร่างที่")), "{k}");
        }
        let mut p = Seen::default();
        draw(&mut p, &m, area, &Theme::LIGHT, &|id| if id == "shape:x" { 1.0 } else { 0.0 });
        assert_eq!(p.words.iter().filter(|w| w.0.trim().is_empty()).count(), 0);
        // a card at the window's foot: its tip over it, inside the window
        let named = Menu::from_bar(vec![MenuItem::cards(vec![card("only", "ดาว: 5 แฉก")]).class("icons x2")], "", Rect::new(100, 20, 80, 30));
        for area in [area, Rect::new(0, 0, 400, 70)] {
            let mut p = Seen::default();
            draw(&mut p, &named, area, &Theme::LIGHT, &|_| 1.0);
            let (_, nr) = named.places(area);
            let only = named.items[0].card_rects(nr[0])[0];
            let tip = p.words.iter().find(|w| w.0 == "ดาว: 5 แฉก").unwrap();
            assert!(tip.2 <= only.y || tip.2 > only.bottom(), "beside its card, not over it: {tip:?} {only:?}");
            assert!(tip.2 > area.y && tip.2 < area.bottom() && tip.1 >= area.x, "{tip:?} in {area:?}");
        }
        // an ordinary row of cards (colours) says its card's words too
        let swatch = Picture::new(16, 16, vec![255u8; 16 * 16 * 4]);
        let colours = Menu::from_bar(vec![MenuItem::cards(vec![Card { id: "c:1".into(), words: "แดง".into(), picture: swatch, chosen: false }])], "", Rect::new(100, 20, 80, 30));
        let mut p = Seen::default();
        draw(&mut p, &colours, area, &Theme::LIGHT, &|_| 1.0);
        assert!(p.words.iter().any(|w| w.0 == "แดง") && p.white >= 1, "{}", p.white);
    }

    #[test]
    fn a_menu_near_the_bottom_opens_above_what_opened_it() {
        let items: Vec<MenuItem> = (0..8).map(|k| MenuItem::new(&format!("v{k}"), "ค่า")).collect();
        let area = Rect::new(0, 0, 800, 600);
        // under a cell at y 560..580: no room below, so its bottom sits at the cell's top
        let mut m = Menu::from_bar(items.clone(), "", Rect::new(100, 560, 80, 20));
        m.above = Some(560);
        let f = m.frame(area);
        assert_eq!(f.paper.bottom(), 558, "above the cell, not over it");
        // room below: under the cell as before
        let mut low = Menu::from_bar(items.clone(), "", Rect::new(100, 100, 80, 20));
        low.above = Some(100);
        assert_eq!(low.frame(area).paper.y, 124);
        // no room above either: moved up as before, inside the window
        let tall: Vec<MenuItem> = (0..40).map(|k| MenuItem::new(&format!("v{k}"), "ค่า")).collect();
        let mut t = Menu::from_bar(tall, "", Rect::new(100, 300, 80, 20));
        t.above = Some(300);
        let f = t.frame(area);
        assert!(f.paper.y >= 0 && f.paper.bottom() <= 600);
    }

    #[test]
    fn a_grid_row_chooses_a_size_by_the_square_under_the_pointer() {
        let items = vec![MenuItem::grid("table_grid", "แทรกตาราง", 10, 8).sample("ตาราง"), MenuItem::line(), MenuItem::new("table_dialog", "แทรกตาราง…")];
        let m = Menu::from_bar(items, "", Rect::new(100, 20, 80, 30));
        let area = Rect::new(0, 0, 1360, 800);
        assert!(m.width >= 10 * GRID + 28, "as wide as the squares: {}", m.width);
        let (_, rows) = m.places(area);
        let g = rows[0];
        assert_eq!(g.h, row() + 8 * GRID + 10);
        let (gx, gy) = grid_origin(g);
        let at = |c: i32, r: i32| (gx + c * GRID + 10, gy + r * GRID + 10);
        // the pointer over the third square across and the second down: 3x2
        let (x, y) = at(2, 1);
        assert_eq!(m.hit(area, x, y), MenuHit::Item("table_grid:3x2".into()));
        assert_eq!(m.hover_key(area, x, y).as_deref(), Some("menu#table_grid:3x2"));
        assert_eq!(m.grid_at.get(), Some((2, 1)));
        // the last square, and the words band (nothing to choose)
        let (x, y) = at(9, 7);
        assert_eq!(m.hit(area, x, y), MenuHit::Item("table_grid:10x8".into()));
        assert_eq!(m.hit(area, g.x + 20, g.y + 5), MenuHit::Inside);
        m.hover_key(area, g.x + 20, g.y + 5);
        assert_eq!(m.grid_at.get(), None, "off the squares the words come back");
        // past the squares' right edge: nothing
        assert_eq!(m.hit(area, gx + 10 * GRID + 3, gy + 5), MenuHit::Inside);
        // the row below the grid is an ordinary one, and the keys pass the grid by
        assert_eq!(m.hit(area, rows[2].x + 20, rows[2].y + 5), MenuHit::Item("table_dialog".into()));
        let mut k = m.clone();
        k.key(area, MenuKey::Down);
        assert_eq!(k.lit, Some(2), "the keys light the next row to choose, not the grid");
        // drawn: the lit squares are the block from the top left to the pointer, the words say the size
        struct Count {
            fills: usize,
            words: Vec<String>,
        }
        impl Painter for Count {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
                if r.w == GRID - 2 && paint(r.x, r.y, -5.0) >> 24 == 70 {
                    self.fills += 1;
                }
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
                self.words.push(s.to_string());
                s.chars().count() as f32 * 8.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 8.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        }
        let t = Theme::default();
        let (x, y) = at(2, 1);
        m.hover_key(area, x, y);
        let mut c = Count { fills: 0, words: Vec::new() };
        draw(&mut c, &m, area, &t, &|_| 0.0);
        assert_eq!(c.fills, 3 * 2, "squares lit from the top left to the pointer");
        assert!(c.words.iter().any(|w| w == "ตาราง 3x2"), "{:?}", c.words);
        m.hover_key(area, 0, 0);
        let mut c = Count { fills: 0, words: Vec::new() };
        draw(&mut c, &m, area, &t, &|_| 0.0);
        assert_eq!(c.fills, 0);
        assert!(c.words.iter().any(|w| w == "แทรกตาราง"), "{:?}", c.words);
        // a menu cut short by a window smaller than the grid never panics
        for h in [0, 10, 100, 200] {
            let small = Rect::new(0, 0, 150, h);
            let _ = m.places(small);
            let _ = m.hit(small, 20, 20);
            m.hover_key(small, 20, 20);
        }
    }

    fn sample_menu() -> Menu {
        Menu::new(
            vec![
                MenuItem::new("new_tab", "แท็บใหม่").keys("Ctrl+T"),
                MenuItem::line(),
                MenuItem::new("zoom", "ซูม").parts(&[("zoom_out", "−"), ("", "100%"), ("zoom_in", "+")]),
                MenuItem::new("quit", "ออก"),
            ],
            1090,
            85,
        )
    }

    /// What a bar draws: its icons (name, x, y, colour), words (words, x, colour), app icons, fills,
    /// and whether glass was laid.
    #[derive(Default)]
    struct Ink {
        icons: Vec<(String, i32, i32, Rgb)>,
        apps: Vec<(String, Rect)>,
        words: Vec<(String, i32, Rgb)>,
        fills: Vec<(Rect, u32)>,
        glass: usize,
        rounds: Vec<Rect>,
    }
    impl Painter for Ink {
        fn fill(&mut self, r: Rect, c: u32) {
            self.fills.push((r, c));
        }
        fn round(&mut self, r: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
            self.rounds.push(r);
        }
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {
            self.glass += 1;
        }
        fn text(&mut self, s: &str, size: f32, x: i32, _: i32, c: Rgb, bold: bool) -> f32 {
            self.words.push((s.into(), x, c));
            self.width(s, size, bold)
        }
        fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
            letters(s) as f32 * size * 0.5
        }
        fn icon(&mut self, name: &str, x: i32, y: i32, c: Rgb) {
            self.icons.push((name.into(), x, y, c));
        }
        fn app_icon(&mut self, name: &str, r: Rect, _: Rgb) {
            self.apps.push((name.into(), r));
        }
    }

    /// phai-display's top bar as a form's bar: the bamboo in the accent colour, the windows as tabs
    /// between the left titles and the right end (72 to 136 px, what does not fit has none, a
    /// click names the tab), titles hidden take no room, faint and warning colours, a battery's
    /// level inside its icon, a line under ก/A for Caps Lock, frosted glass under a `top` bar, and
    /// the room growing with the desktop's words.
    #[test]
    fn a_desktop_top_bar_holds_windows_and_states() {
        let text = "start | @mark-18:accent ไผ่\n>\ndrive | @disk-16\nbattery | @battery-16 80%\nsound | @sound-16 40%\nlang | @lang-th-16\nclock | อา. 6 ธ.ค.  14:05";
        let t = bar_titles(text);
        assert_eq!(t.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["start", "drive", "battery", "sound", "lang", "clock"]);
        assert_eq!(bar_titles("@mark-18:accent")[0].name, "mark-18", "named by its icon, not its colour");
        let r = Rect::new(0, 0, 1280, 28);
        let tab = |k: usize| BarTab { name: format!("win{k}"), words: format!("หน้าต่าง {k}"), icon: "folder".into(), front: k == 1, faint: k == 2 };
        let mut bar = Bar { tabs: (0..3).map(tab).collect(), ..Bar::default() };
        let m = bar_layout(r, &t, &bar);
        let start = m.titles[0].unwrap();
        let drive = m.titles[1].unwrap();
        assert_eq!(m.tabs.len(), 3);
        assert_eq!(m.tabs[0].x, start.right() + 10, "after the bamboo");
        assert!(m.tabs.iter().all(|tr| (TAB_MIN..=TAB_MAX).contains(&tr.w) && tr.right() <= drive.x - 12));
        // a drive hidden: no room kept, the clock still at the right end
        bar.hidden = vec!["drive".into(), "battery".into()];
        let h = bar_layout(r, &t, &bar);
        assert!(h.titles[1].is_none() && h.titles[2].is_none());
        assert_eq!(h.titles[5].unwrap().right(), 1280 - 6);
        assert!(h.titles[3].unwrap().x > drive.x, "the sound moves right");
        // more windows than fit: the first that fit, none past the right end
        bar.tabs = (0..40).map(tab).collect();
        let many = bar_layout(r, &t, &bar);
        assert!(many.tabs.len() < 40 && many.tabs.len() > 5);
        assert!(many.tabs.last().unwrap().right() <= h.titles[3].unwrap().x - 12);
        // a narrow bar: no tabs rather than tabs under the titles; nothing past the bar
        for w in [0, 60, 200, 300] {
            let n = bar_layout(Rect::new(0, 0, w, 28), &t, &bar);
            assert!(n.tabs.iter().all(|tr| tr.right() <= w), "{w}");
            assert!(n.titles.iter().flatten().all(|p| p.x >= 6 && p.right() <= w - 6), "{w}");
        }
        // larger words: more room for each title, the bar's places still inside it
        let big = Bar { text_k: 24.0 / 13.0, ..Bar::default() };
        let b = bar_layout(Rect::new(0, 0, 1920, 52), &t, &big);
        let own = bar_layout(Rect::new(0, 0, 1920, 52), &t, &Bar::default());
        assert!(b.titles[5].unwrap().w > own.titles[5].unwrap().w);
        assert!(b.titles.iter().flatten().all(|p| p.y >= 0 && p.bottom() <= 52));
        // drawn: glass under a top bar, the bamboo's icon in the accent, a muted sound faint, a low
        // battery amber with no level, a full one's level, Caps Lock's line under the lang icon
        let th = Theme::default();
        let mut s = Bar { tabs: (0..3).map(tab).collect(), faint: vec!["sound".into()], levels: vec![("battery".into(), 0.5)], under: vec!["lang".into()], ..Bar::default() };
        let mut ink = Ink::default();
        draw_bar_with(&mut ink, r, &t, "", &th, &|_| 0.0, &s, true);
        assert_eq!(ink.glass, 1);
        let icon = |ink: &Ink, n: &str| ink.icons.iter().find(|i| i.0 == n).cloned().unwrap();
        assert_eq!(icon(&ink, "mark-18").3, th.accent);
        assert_eq!(icon(&ink, "sound-16").3, th.dim);
        assert_eq!(icon(&ink, "battery-16").3, th.text);
        let bat = icon(&ink, "battery-16");
        assert!(ink.fills.iter().any(|(f, _)| *f == Rect::new(bat.1 + 3, bat.2 + 6, 4, 4)), "half full: 4 of 8");
        let lang = icon(&ink, "lang-th-16");
        assert!(ink.fills.iter().any(|(f, _)| *f == Rect::new(lang.1 + 4, lang.2 + 17, 8, 2)), "the Caps line");
        assert_eq!(ink.apps.len(), 3, "each tab its program's icon");
        // a dot at an icon's corner, only on the title that has one, inside the bar at any size of words
        for k in [1.0, 24.0 / 13.0] {
            let (mut with, mut without) = (Ink::default(), Ink::default());
            let b = Bar { text_k: k, ..Bar::default() };
            draw_bar_with(&mut without, r, &t, "", &th, &|_| 0.0, &b, true);
            draw_bar_with(&mut with, r, &t, "", &th, &|_| 0.0, &Bar { dots: vec!["sound".into()], ..b }, true);
            assert_eq!(with.rounds.len(), without.rounds.len() + 1);
            let at = icon(&with, "sound-16");
            let dot = with.rounds.iter().find(|x| x.w == 7 && x.h == 7).unwrap();
            assert!(dot.x > at.1 + 8 && dot.right() <= at.1 + 17 && dot.y >= r.y, "{dot:?} {at:?}");
        }
        assert_eq!(ink.words.iter().find(|w| w.0 == "หน้าต่าง 2").unwrap().2, th.dim, "minimized: faint");
        s.warn = vec!["battery".into()];
        let mut ink = Ink::default();
        draw_bar_with(&mut ink, r, &t, "", &th, &|_| 0.0, &s, false);
        assert_eq!(ink.glass, 0);
        let bat = icon(&ink, "battery-16");
        assert_eq!(bat.3, WARN);
        assert!(!ink.fills.iter().any(|(f, _)| f.x == bat.1 + 3 && f.y == bat.2 + 6), "low: no level");
        // an icon changed by its level, its colour word kept; others untouched
        let t2 = set_bar_icon(text, "sound", "mute-16");
        let t2 = set_bar_icon(&t2, "start", "mark-16");
        let b = bar_titles(&t2);
        assert_eq!((b[3].icon.as_str(), b[3].words.as_str()), ("mute-16", "40%"));
        assert_eq!(b[0].icon, "mark-16:accent");
        assert_eq!(&b[1..3], &t[1..3]);
        assert_eq!(bar_titles(&set_bar_icon(text, "lang", ""))[4].icon, "");
        assert_eq!(set_bar_icon(text, "nothing", "x"), text);
        // a logo in its own colours: the painter's colour icon, at the size its name ends in; faint, in one colour as the rest
        let logo = bar_titles("start | @mark-18:own ไผ่");
        let mut ink = Ink::default();
        draw_bar_with(&mut ink, r, &logo, "", &th, &|_| 0.0, &Bar::default(), true);
        assert_eq!((ink.apps.len(), ink.icons.len()), (1, 0));
        let mut ink = Ink::default();
        draw_bar_with(&mut ink, r, &logo, "", &th, &|_| 0.0, &Bar { faint: vec!["start".into()], ..Bar::default() }, true);
        assert_eq!((ink.apps.len(), icon(&ink, "mark-18").3), (0, th.dim));
        // the bar with nothing said of it draws as before
        let mut a = Ink::default();
        let mut b = Ink::default();
        draw_bar(&mut a, r, &t, "", &th, &|_| 0.0);
        draw_bar_with(&mut b, r, &t, "", &th, &|_| 0.0, &Bar::default(), false);
        assert_eq!((a.icons, a.words), (b.icons, b.words));
    }

    /// A desktop's top bar (phai-os's request 6, phai-display's `menubar` by hand): the bamboo with
    /// its words, the menus, and at the right end the language, the sound and the clock; on a
    /// narrow bar the menus go first, the status stays; the clock's words change alone.
    #[test]
    fn a_top_bar_with_icons_and_a_right_end() {
        let text = "start | @mark ไผ่
file | ไฟล์
edit | แก้ไข
>
@lang-th
sound | @sound-16 40%
clock | อา. 6 ธ.ค.  14:05";
        let t = bar_titles(text);
        assert_eq!(t.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["start", "file", "edit", "lang-th", "sound", "clock"]);
        assert_eq!((t[0].icon.as_str(), t[0].words.as_str(), t[0].right), ("mark", "ไผ่", false));
        assert_eq!((t[3].icon.as_str(), t[3].words.as_str(), t[3].right), ("lang-th", "", true));
        assert!(t[5].right && t[5].icon.is_empty());
        let r = Rect::new(0, 0, 1280, 28);
        let p = bar_places(r, &t);
        let p: Vec<Rect> = p.into_iter().map(|p| p.expect("all fit on a wide bar")).collect();
        assert_eq!(p[5].right(), 1280 - 6, "the clock at the right end");
        assert!(p[3].right() < p[4].x && p[4].right() < p[5].x, "the right end in order");
        assert!(p[0].x == 6 && p[0].right() < p[1].x, "the bamboo first");
        assert_eq!(p[3].w, 32, "an icon alone");
        // narrow: the menus give way from the last, the status stays
        let p = bar_places(Rect::new(0, 0, 400, 28), &t);
        assert!(p[3].is_some() && p[4].is_some() && p[5].is_some());
        assert!(p[2].is_none());
        let left_end = p.iter().take(3).flatten().map(|r| r.right()).max().unwrap_or(0);
        assert!(left_end < p[3].unwrap().x, "nothing overlaps");
        // tiny: nothing runs past the bar
        for w in [0, 10, 60, 200] {
            let r = Rect::new(0, 0, w, 28);
            assert!(bar_places(r, &t).iter().flatten().all(|p| p.x >= 6 && p.right() <= w - 6), "{w}");
        }
        // the clock's minute turns, the sound's level changes; nothing else does
        let t2 = set_bar_words(text, "clock", "อา. 6 ธ.ค.  14:06");
        let t2 = set_bar_words(&t2, "sound", "@55%
|x");
        let b = bar_titles(&t2);
        assert_eq!(b[5].words, "อา. 6 ธ.ค.  14:06");
        assert_eq!((b[4].icon.as_str(), b[4].words.as_str()), ("sound-16", "55%  x"));
        assert_eq!(&b[..4], &t[..4]);
        assert_eq!(set_bar_words(text, "nothing", "x"), text);
        // an old bar, one title a line, is as before
        let old = bar_titles("file | ไฟล์
แก้ไข");
        assert_eq!((old[1].name.as_str(), old[1].words.as_str(), old[1].right), ("แก้ไข", "แก้ไข", false));
    }

    #[test]
    fn a_menu_drops_from_its_button_and_finds_its_rows() {
        let m = sample_menu();
        let area = Rect::new(0, 0, 1100, 720);
        let (paper, rows) = m.places(area);
        assert_eq!((paper.right(), paper.y), (1090, 85), "its top-right corner under the button");
        assert_eq!(paper.h, 8 * 2 + 30 * 3 + 9);
        assert_eq!(m.hit(area, rows[0].x + 50, rows[0].y + 10), MenuHit::Item("new_tab".into()));
        assert_eq!(m.hit(area, rows[1].x + 50, rows[1].y + 5), MenuHit::Inside, "a line is nothing to choose");
        let parts = Menu::part_rects(rows[2], &m.items[2].parts);
        assert!(Menu::part_rects(rows[2], &[("en".into(), "English".into())])[0].w > parts[0].w, "English wider than −");
        assert_eq!(m.hit(area, parts[2].x + 5, parts[2].y + 5), MenuHit::Part("zoom_in".into()), "a small button: the menu stays");
        assert_eq!(m.hit(area, parts[1].x + 5, parts[1].y + 5), MenuHit::Inside, "100% is words only");
        assert_eq!(m.hit(area, rows[2].x + 20, rows[2].y + 10), MenuHit::Inside, "the zoom row's own words");
        assert_eq!(m.hit(area, 10, 10), MenuHit::Outside);
        assert_eq!(m.hover_key(area, rows[3].x + 50, rows[3].y + 10), Some("menu#quit".into()));
        // a window too short: the menu moves up to stay inside
        let small = Rect::new(0, 0, 400, 150);
        let (paper, _) = m.places(small);
        assert!(paper.y >= 0 && paper.bottom() <= 150 && paper.x >= 0);
    }

    /// Records what a menu draws: (face, words, x, bold), how many times words were measured,
    /// the clips asked.
    #[derive(Default)]
    struct Rec {
        words: Vec<(String, String, i32, bool)>,
        measures: usize,
        clips: Vec<Option<Rect>>,
    }
    impl Painter for Rec {
        fn fill(&mut self, _: Rect, _: u32) {}
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, size: f32, x: i32, _: i32, _: Rgb, bold: bool) -> f32 {
            self.words.push((String::new(), s.into(), x, bold));
            self.width(s, size, bold)
        }
        fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
            self.measures += 1;
            letters(s) as f32 * size * 0.5
        }
        fn text_face(&mut self, face: &str, s: &str, size: f32, x: i32, _: i32, _: Rgb, bold: bool) -> f32 {
            self.words.push((face.into(), s.into(), x, bold));
            self.width_face(face, s, size, bold)
        }
        fn width_face(&mut self, _: &str, s: &str, size: f32, _: bool) -> f32 {
            self.measures += 1;
            letters(s) as f32 * size * 0.6
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        fn clip(&mut self, r: Option<Rect>) {
            self.clips.push(r);
        }
    }

    /// Word's font menu: headings over its groups, each font in its face with a sample.
    fn fonts(n: usize) -> Vec<MenuItem> {
        let mut v = vec![
            MenuItem::heading("ฟอนต์ของธีม"),
            MenuItem::new("font_theme_head", "Sarabun").face("Sarabun").sample("(หัวเรื่อง)"),
            MenuItem::new("font_theme_body", "Sarabun").face("Sarabun").sample("(เนื้อความ)"),
            MenuItem::heading("ใช้ล่าสุด"),
            MenuItem::new("font_recent_0", "Noto Sans Thai").face("Noto Sans Thai").sample("สวัสดี"),
            MenuItem::heading("ฟอนต์ทั้งหมด"),
        ];
        v.extend((0..n).map(|i| MenuItem::new(&format!("font_{i}"), &format!("Font {i}")).face(&format!("Font {i}")).sample("สวัสดี")));
        v
    }

    /// A heading is nothing to choose: a click on it, ↑ ↓ pass it by (lines and rows that are
    /// off too), round from the ends; Home End; Enter chooses the lit row. A menu of headings
    /// alone, or of nothing, lights nothing.
    /// A row that stays: a click or Enter on it is a `Part` (the menu stays open), the other rows
    /// close it as before; one turned off stays quiet.
    #[test]
    fn a_row_that_stays_keeps_the_menu_open() {
        let mut m = Menu::new(vec![MenuItem::new("all", "(เลือกทั้งหมด)").stays(), MenuItem::new("v:0", "ก").icon("ok").stays(), MenuItem::new("v:1", "ข").stays().off(true), MenuItem::new("ok", "ตกลง")], 400, 0);
        let area = Rect::new(0, 0, 400, 400);
        let (_, rows) = m.places(area);
        assert_eq!(m.hit(area, rows[1].x + 50, rows[1].y + 5), MenuHit::Part("v:0".into()));
        assert_eq!(m.hit(area, rows[2].x + 50, rows[2].y + 5), MenuHit::Inside, "off");
        assert_eq!(m.hit(area, rows[3].x + 50, rows[3].y + 5), MenuHit::Item("ok".into()));
        m.key(area, MenuKey::Home);
        assert_eq!(m.key(area, MenuKey::Enter), MenuHit::Part("all".into()));
        m.key(area, MenuKey::End);
        assert_eq!(m.key(area, MenuKey::Enter), MenuHit::Item("ok".into()));
    }

    #[test]
    fn headings_are_passed_by_keys_and_clicks() {
        let mut m = Menu::new(
            vec![
                MenuItem::heading("ฟอนต์ของธีม"),
                MenuItem::new("a", "Sarabun"),
                MenuItem::new("b", "Noto Sans Thai"),
                MenuItem::heading("ใช้ล่าสุด"),
                MenuItem::new("c", "IBM Plex Sans Thai"),
                MenuItem::line(),
                MenuItem::new("d", "วาง").off(true),
            ],
            400,
            0,
        );
        let area = Rect::new(0, 0, 400, 400);
        let (paper, rows) = m.places(area);
        assert_eq!(rows[0].h, 24, "a heading's row is smaller");
        assert_eq!(paper.h, 8 * 2 + 24 * 2 + 30 * 4 + 9);
        assert_eq!(m.hit(area, rows[0].x + 50, rows[0].y + 5), MenuHit::Inside, "a heading: nothing to choose");
        assert_eq!(m.hover_key(area, rows[0].x + 50, rows[0].y + 5), None, "and it does not light");
        assert_eq!(m.hit(area, rows[1].x + 50, rows[1].y + 5), MenuHit::Item("a".into()));
        let mut seen = Vec::new();
        for _ in 0..4 {
            m.key(area, MenuKey::Down);
            seen.push(m.lit.unwrap());
        }
        assert_eq!(seen, [1, 2, 4, 1], "headings, the line and the row that is off passed by; round from the end");
        m.key(area, MenuKey::Up);
        assert_eq!(m.lit, Some(4), "↑ from the first: the last");
        assert_eq!(m.key(area, MenuKey::Enter), MenuHit::Item("c".into()));
        m.key(area, MenuKey::Home);
        assert_eq!(m.lit, Some(1));
        m.key(area, MenuKey::End);
        assert_eq!(m.lit, Some(4));
        // the program changed the rows under the lit one: Enter chooses nothing that is gone
        m.items.truncate(3);
        assert_eq!(m.key(area, MenuKey::Enter), MenuHit::Inside);
        // headings alone; nothing at all
        for items in [vec![MenuItem::heading("ฟอนต์ของธีม"), MenuItem::heading("ใช้ล่าสุด")], vec![]] {
            let mut m = Menu::new(items, 400, 0);
            for k in [MenuKey::Down, MenuKey::Up, MenuKey::PageDown, MenuKey::PageUp, MenuKey::Home, MenuKey::End] {
                assert_eq!(m.key(area, k), MenuHit::Inside);
                assert_eq!(m.lit, None);
            }
            assert_eq!(m.key(area, MenuKey::Enter), MenuHit::Inside);
            let (paper, _) = m.places(area);
            assert_eq!(m.hit(area, paper.x + 20, paper.y + 4), MenuHit::Inside);
            draw(&mut Rec::default(), &m, area, &Theme::PHAI, &|_| 0.0);
        }
        // one row
        let mut one = Menu::new(vec![MenuItem::new("x", "x")], 400, 0);
        one.key(area, MenuKey::Up);
        assert_eq!((one.lit, one.key(area, MenuKey::Enter)), (Some(0), MenuHit::Item("x".into())));
    }

    /// A menu with no icons has no empty icons' column: its words start near the edge; one icon in it, and every
    /// row's words start past the column (Word's เปลี่ยนตัวพิมพ์ against its ค้นหา).
    /// A row of cards of class `named` (Word's themes): each card taller by its name's line, the name drawn
    /// under its picture's frame.
    #[test]
    fn named_cards_say_their_names_under_them() {
        let pic = Picture::new(40, 30, vec![255u8; 40 * 30 * 4]);
        let card = |id: &str| Card { id: id.into(), words: id.into(), picture: pic.clone(), chosen: false };
        let plain = MenuItem::cards(vec![card("a"), card("b")]);
        let named = MenuItem::cards(vec![card("Office"), card("b")]).class("named");
        assert_eq!(named.card_size().1, plain.card_size().1 + NAME_H);
        assert_eq!(named.card_size().0, plain.card_size().0);
    }

    #[test]
    fn no_icons_no_empty_column() {
        let area = Rect::new(0, 0, 400, 600);
        for (with_icon, want) in [(false, 14), (true, 42)] {
            let mut first = MenuItem::new("a", "ประโยคปกติ");
            if with_icon {
                first = first.icon("find");
            }
            let m = Menu::new(vec![first, MenuItem::new("b", "ตัวพิมพ์เล็ก")], 400, 0);
            let (_, rows) = m.places(area);
            let mut p = Rec::default();
            draw(&mut p, &m, area, &Theme::PHAI, &|_| 0.0);
            let x = p.words.iter().find(|w| w.1 == "ตัวพิมพ์เล็ก").expect("drawn").2;
            assert_eq!(x, rows[1].x + want, "icon {with_icon}");
        }
    }

    /// Each font's name in its own face, its sample dim at the row's end in the same face; a
    /// heading in the menu's own words, bold; a very long name cut to fit, measured a few times only.
    #[test]
    fn a_font_row_in_its_face_with_a_sample() {
        let mut items = fonts(0);
        items.push(MenuItem::new("long", &"ยาว".repeat(5000)).face("Long").sample("สวัสดี"));
        let m = Menu::new(items, 400, 0);
        let area = Rect::new(0, 0, 400, 600);
        let (_, rows) = m.places(area);
        let mut p = Rec::default();
        draw(&mut p, &m, area, &Theme::PHAI, &|_| 0.0);
        let at = |w: &str| p.words.iter().find(|x| x.1 == w).cloned().unwrap_or_else(|| panic!("{w} drawn"));
        assert_eq!(at("ฟอนต์ของธีม"), (String::new(), "ฟอนต์ของธีม".into(), rows[0].x + 10, true), "a heading: the menu's own words, bold");
        let name = at("Noto Sans Thai");
        let sample = at("สวัสดี");
        assert_eq!((name.0.as_str(), sample.0.as_str()), ("Noto Sans Thai", "Noto Sans Thai"), "the name and its sample in the font's face");
        assert!(sample.2 > name.2 + 100 && sample.2 < rows[4].right(), "the sample at the row's end");
        assert_eq!(at("(หัวเรื่อง)").0, "Sarabun");
        // the long name: cut with … to fit before its sample, and not measured 5,000 times
        let long = p.words.iter().find(|w| w.0 == "Long" && w.1.ends_with('…')).expect("the long name, cut");
        let size = crate::desktop::or_own(13.0);
        let room = rows[6].w - (words_x(&m.items) + 2) - (letters("สวัสดี") as f32 * size * 0.6) as i32 - 12;
        assert!(letters(&long.1) as f32 * size * 0.6 <= room as f32, "it fits");
        assert!(p.measures < 200, "measured {} times", p.measures);
        // a menu without faces is drawn as before: no face asked
        let mut p = Rec::default();
        draw(&mut p, &sample_menu(), Rect::new(0, 0, 1100, 720), &Theme::PHAI, &|_| 0.0);
        assert!(p.words.iter().all(|w| w.0.is_empty()) && p.clips.is_empty());
    }

    /// Thousands of fonts: the menu is cut to the window under its box and scrolls; End, Home,
    /// PageDown, ↓ and a row lit by the program keep the lit row in view; only the rows in view
    /// are drawn; the wheel on it scrolls three rows a notch, off it is not the menu's.
    #[test]
    fn two_thousand_fonts_scroll_with_the_lit_row_in_view() {
        let mut m = Menu::new(fonts(2000), 500, 100);
        let area = Rect::new(0, 0, 800, 600);
        let f = m.frame(area);
        assert_eq!((f.paper.y, f.paper.bottom()), (100, 600), "under its box to the window's bottom");
        assert!(f.up.is_some() && f.down.is_some() && f.view.h > 0 && f.view.h < 500);
        assert_eq!(f.content, 24 * 3 + 30 * 2003);
        let in_view = |m: &Menu| {
            let f = m.frame(area);
            let (_, rows) = m.places(area);
            let r = rows[m.lit.expect("a row lit")];
            r.y >= f.view.y && r.bottom() <= f.view.bottom()
        };
        m.key(area, MenuKey::End);
        assert_eq!(m.lit, Some(2005));
        assert!(in_view(&m) && m.frame(area).scroll == m.frame(area).max_scroll(), "the last row at the bottom");
        let mut p = Rec::default();
        draw(&mut p, &m, area, &Theme::PHAI, &|_| 0.0);
        assert!(p.words.iter().any(|w| w.1 == "Font 1999"));
        assert!(p.words.len() < 2 * (f.view.h / 30 + 2) as usize, "only the rows in view: {} words drawn", p.words.len());
        assert_eq!(p.clips.first(), Some(&Some(f.view)), "rows cut at the arrows");
        assert_eq!(p.clips.last(), Some(&None));
        m.key(area, MenuKey::Down);
        assert_eq!((m.lit, m.frame(area).scroll), (Some(1), 0), "round to the first, its heading shown");
        m.key(area, MenuKey::PageDown);
        let page = (f.view.h / 30) as usize;
        assert!(m.lit.unwrap() > page && in_view(&m), "a view's worth down");
        m.key(area, MenuKey::PageUp);
        assert_eq!(m.lit, Some(1));
        m.light(area, 1000);
        assert!(in_view(&m), "a row the program lights (the font in use) is shown");
        m.key(area, MenuKey::Home);
        assert_eq!(m.frame(area).scroll, 0);
        // the wheel on the menu: three rows a notch, kept in reach; off it, not the menu's
        let (x, y) = (f.view.x + 50, f.view.y + 50);
        assert!(m.wheel(area, x, y, 1));
        assert_eq!(m.frame(area).scroll, 90);
        assert!(m.wheel(area, x, y, -5));
        assert_eq!(m.frame(area).scroll, 0, "not above the first");
        assert!(m.wheel(area, x, y, i32::MAX));
        assert_eq!(m.frame(area).scroll, m.frame(area).max_scroll(), "not past the last");
        assert!(!m.wheel(area, 5, 5, 1), "off the menu");
        // the window grew: the scroll kept in reach
        let big = Rect::new(0, 0, 800, 100_000);
        assert_eq!(m.frame(big).scroll, 0);
        assert!(m.frame(big).up.is_none());
        // a click on a row in view chooses it; one scrolled out of view is not there to choose
        m.key(area, MenuKey::Home);
        let (_, rows) = m.places(area);
        assert_eq!(m.hit(area, rows[1].x + 50, rows[1].y + 5), MenuHit::Item("font_theme_head".into()));
        m.scroll_by(area, 3000);
        let (_, rows) = m.places(area);
        assert_eq!(m.hit(area, rows[1].x + 50, rows[1].y.max(-1000) + 5), MenuHit::Outside, "above the paper now");
        let r = rows.iter().position(|r| r.y >= f.view.y && r.bottom() <= f.view.bottom()).unwrap();
        assert_eq!(m.hit(area, rows[r].x + 50, rows[r].y + 5), MenuHit::Item(m.items[r].id.clone()));
    }

    /// The small arrows: a click scrolls a row, resting on one scrolls 15 rows a second; at an
    /// end the arrow does nothing; neither chooses anything, both light.
    #[test]
    fn the_arrows_scroll_a_tall_menu() {
        let mut m = Menu::new(fonts(200), 500, 100);
        let area = Rect::new(0, 0, 800, 600);
        let f = m.frame(area);
        let (up, down) = (f.up.unwrap(), f.down.unwrap());
        let (ux, uy, dx, dy) = (up.x + 20, up.y + 4, down.x + 20, down.y + 4);
        assert_eq!(m.hit(area, ux, uy), MenuHit::Inside);
        assert_eq!(m.hit(area, dx, dy), MenuHit::Inside);
        assert_eq!(m.hover_key(area, ux, uy).as_deref(), Some("menu#^up"));
        assert_eq!(m.hover_key(area, dx, dy).as_deref(), Some("menu#^down"));
        assert_eq!(m.press(area, ux, uy), MenuHit::Inside);
        assert_eq!(m.frame(area).scroll, 0, "at the top the top arrow does nothing");
        assert_eq!(m.press(area, dx, dy), MenuHit::Inside);
        assert_eq!(m.frame(area).scroll, 30, "a click: a row");
        assert!(m.rest(area, dx, dy, 0.1));
        assert_eq!(m.frame(area).scroll, 30 + 45, "resting 0.1 s: a row and a half");
        assert!(m.rest(area, dx, dy, 0.001) && m.frame(area).scroll == 76, "a pixel at the least");
        assert!(m.rest(area, dx, dy, 99.0) && m.frame(area).scroll == 76 + 45, "a long pause is not a jump");
        assert!(!m.rest(area, dx, dy, f32::NAN) || m.frame(area).scroll == 122);
        assert!(m.rest(area, ux, uy, 0.1));
        assert!(!m.rest(area, f.view.x + 20, f.view.y + 20, 0.1), "on a row: nothing");
        m.key(area, MenuKey::End);
        assert!(!m.rest(area, dx, dy, 0.1), "at the end the bottom arrow does nothing");
        assert_eq!(m.press(area, f.paper.x - 5, f.paper.y + 5), MenuHit::Outside);
        // a press on a row is a hit
        let (_, rows) = m.places(area);
        let r = rows[m.lit.unwrap()];
        assert_eq!(m.press(area, r.x + 50, r.y + 5), MenuHit::Item("font_199".into()));
        // drawn: the arrows' chevrons
        let mut p = Rec::default();
        draw(&mut p, &m, area, &Theme::PHAI, &|k| if k == "^up" { 1.0 } else { 0.0 });
    }

    /// What if the window is small or the menu opens at its edge: a window smaller than three
    /// rows, none at all, opened at the very bottom or past the right edge; it stays inside,
    /// nothing panics.
    #[test]
    fn a_tall_menu_at_the_window_s_edges() {
        let area = Rect::new(0, 0, 800, 600);
        // at the bottom: too little room below, it takes the whole window
        let m = Menu::new(fonts(2000), 500, 580);
        let f = m.frame(area);
        assert_eq!((f.paper.y, f.paper.h), (0, 600));
        // past the right edge, wider than the window
        let mut wide = Menu::new(fonts(10), 2000, 50);
        wide.width = 5000;
        let f = wide.frame(area);
        assert!(f.paper.x >= 0 && f.paper.right() <= 800);
        // short windows, none at all
        for h in [70, 50, 30, 10, 1, 0] {
            for w in [400, 10, 0] {
                let area = Rect::new(0, 0, w, h);
                let mut m = Menu::new(fonts(2000), 300, 20);
                let f = m.frame(area);
                assert!(f.paper.y >= 0 && f.paper.bottom() <= h.max(0) && f.view.h >= 0 && f.view.w >= 0, "{w}x{h}: {f:?}");
                for k in [MenuKey::Down, MenuKey::PageDown, MenuKey::End, MenuKey::PageUp, MenuKey::Up, MenuKey::Home] {
                    m.key(area, k);
                }
                m.wheel(area, 5, 5, 3);
                m.rest(area, 5, 5, 0.1);
                let _ = m.press(area, 5, 5);
                draw(&mut Rec::default(), &m, area, &Theme::PHAI, &|_| 0.0);
            }
        }
        // a short menu near the bottom moves up whole, as before (no arrows)
        let m = Menu::new(vec![MenuItem::new("a", "a"), MenuItem::new("b", "b")], 400, 590);
        let f = m.frame(area);
        assert!(f.up.is_none() && f.paper.bottom() == 600);
    }

    /// The form gives an open menu the wheel (phai-app's wheel goes to [`crate::Form::scroll`])
    /// and ↑ ↓ Home End ([`crate::Form::type_key`]); Enter is left to the program.
    #[test]
    fn the_form_gives_an_open_menu_the_wheel_and_the_keys() {
        static F: crate::Form = crate::Form { name: "F", title: "", size: [800, 600], controls: &[] };
        let area = Rect::new(0, 0, 800, 600);
        let mut live = crate::Live { menu: Some(Menu::new(fonts(500), 500, 100)), ..crate::Live::default() };
        let f = live.menu.as_ref().unwrap().frame(area);
        assert!(F.scroll(area, &mut live, f.view.x + 10, f.view.y + 10, 2));
        assert_eq!(live.menu.as_ref().unwrap().frame(area).scroll, 180);
        assert!(!F.scroll(area, &mut live, 5, 5, 2), "off the menu: not the menu's");
        let mut p = Rec::default();
        assert!(F.type_key(&mut p, area, &mut live, crate::EditKey::End));
        assert_eq!(live.menu.as_ref().unwrap().lit, Some(505));
        assert!(F.type_key(&mut p, area, &mut live, crate::EditKey::Down));
        assert_eq!(live.menu.as_ref().unwrap().lit, Some(1));
        assert!(!F.type_key(&mut p, area, &mut live, crate::EditKey::Enter), "Enter: the program's");
        assert_eq!(live.menu.as_mut().unwrap().key(area, MenuKey::Enter), MenuHit::Item("font_theme_head".into()));
    }

    /// What a test painter was asked to draw: its icons (name, place, colour), its fills and frost.
    #[derive(Default)]
    struct Seen {
        icons: Vec<(String, i32, i32, Rgb)>,
        images: Vec<Rect>,
        fills: Vec<(Rect, u32)>,
        frost: Vec<Rect>,
        words: Vec<(String, i32, i32)>,
    }
    impl Painter for Seen {
        fn fill(&mut self, r: Rect, c: u32) {
            self.fills.push((r, c));
        }
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn frost(&mut self, r: Rect, _: f32, _: f32) {
            self.frost.push(r);
        }
        fn text(&mut self, s: &str, _: f32, x: i32, b: i32, _: Rgb, _: bool) -> f32 {
            self.words.push((s.into(), x, b));
            0.0
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn icon(&mut self, name: &str, x: i32, y: i32, c: Rgb) {
            self.icons.push((name.into(), x, y, c));
        }
        fn image(&mut self, _: &[u8], _: usize, _: usize, dest: Rect) {
            self.images.push(dest);
        }
    }

    /// A row of class `colour`: Studio's colour icon (the ribbon's) in the icon's place, not a line icon; a
    /// name the colour icons do not have draws nothing; a row without it, its line icon as before.
    #[test]
    fn a_row_of_class_colour_draws_studio_s_colour_icon() {
        let m = Menu::new(
            vec![
                MenuItem::new("merge", "ผสานเซลล์").icon("merge-cells").class("colour"),
                MenuItem::new("none", "ไม่มี").icon("no-such-icon").class("colour"),
                MenuItem::new("cut", "ตัด").icon("cut"),
            ],
            400,
            0,
        );
        let area = Rect::new(0, 0, 400, 300);
        let mut p = Seen::default();
        draw(&mut p, &m, area, &Theme::default(), &|_| 0.0);
        let (_, rows) = m.places(area);
        assert_eq!(p.images, [Rect::new(rows[0].x + 12, rows[0].y + (rows[0].h - 16) / 2, 16, 16)], "the colour icon, once, in the icon's place");
        assert!(!p.icons.iter().any(|i| i.0.starts_with("merge-cells") || i.0.starts_with("no-such-icon")), "no line icon for a colour row");
        assert!(p.icons.iter().any(|i| i.0 == "cut-16"), "a row without the class: its line icon");
    }

    /// A row of class `swatch tile-yellow`: a square of that colour where its icon goes, with no icon (a
    /// category's colour in สารไผ่'s หมวด menu); faded when the row is off.
    #[test]
    fn a_swatch_row_shows_its_colour() {
        #[derive(Default)]
        struct Seen(Vec<(Rect, u32)>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, f: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push((r, f(r.x, r.y, 1.0)));
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                s.chars().count() as f32 * 8.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 8.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        let y = crate::modern::tile_colour("tile-yellow");
        let mut p = Seen::default();
        let m = Menu::new(vec![MenuItem::new("cat_0", "หมวดสีเหลือง").class("swatch tile-yellow"), MenuItem::new("cat_1", "ปิด").class("swatch tile-red").off(true)], 400, 0);
        draw(&mut p, &m, Rect::new(0, 0, 800, 600), &Theme::LIGHT, &|_| 0.0);
        assert!(p.0.iter().any(|(r, c)| r.w == 16 && r.h == 16 && *c == crate::rgba(y.0, y.1, y.2, 255)), "a yellow square");
        let red = crate::modern::tile_colour("tile-red");
        assert!(p.0.iter().any(|(r, c)| r.w == 16 && *c == crate::rgba(red.0, red.1, red.2, 110)), "faded when off");
    }

    /// A row of class `tile tile-red`: its icon white on a red tile (Look 2's Phai menu); a row
    /// without it, its icon as before.
    #[test]
    fn a_row_s_icon_on_a_tile_of_its_colour() {
        let m = Menu::new(vec![MenuItem::new("off", "ปิดเครื่อง").icon("power").class("tile tile-red"), MenuItem::new("plain", "เปิด").icon("forward")], 400, 0);
        let area = Rect::new(0, 0, 400, 300);
        let mut p = Seen::default();
        draw(&mut p, &m, area, &Theme::default(), &|_| 0.0);
        let (_, rows) = m.places(area);
        let power = p.icons.iter().find(|i| i.0 == "power-16").expect("the tile's icon");
        assert_eq!(power.3, (255, 255, 255), "white on its tile");
        assert_eq!((power.1, power.2), (rows[0].x + 8 + 3, rows[0].y + (rows[0].h - 22) / 2 + 3), "in the middle of a 22 px tile");
        assert_ne!(p.icons.iter().find(|i| i.0 == "forward-16").map(|i| i.3), Some((255, 255, 255)), "no tile: the menu's icon colour");
    }

    /// A row with a side menu (รายการล่าสุด): an arrow at its end; the pointer on it opens the side
    /// menu against the paper's right edge, level with it; the side menu's rows are chosen, its row
    /// itself chooses nothing and lights while its side menu is open; another row or off both
    /// closes it; with no room at the right it opens at the left.
    #[test]
    fn a_side_menu_opens_beside_its_row() {
        let recent = vec![MenuItem::new("recent:0", "เครื่องคิดเลข"), MenuItem::new("recent:1", "ไฟล์"), MenuItem::new("", "ยังไม่มี").off(true)];
        let items = vec![MenuItem::new("about", "เกี่ยวกับ"), MenuItem::new("recent", "รายการล่าสุด").sub(recent), MenuItem::new("lock", "ล็อก")];
        let area = Rect::new(0, 0, 800, 600);
        let mut m = Menu::new(items.clone(), 300, 40);
        let (paper, rows) = m.places(area);
        assert!(m.sub_frame(area).is_none(), "closed until the pointer comes");
        assert!(m.point(area, rows[1].x + 10, rows[1].y + 5), "opened");
        assert_eq!(m.sub_open, Some(1));
        let (side, places) = m.sub_frame(area).unwrap();
        assert_eq!(side.x, paper.right() - 1, "against the paper's right edge");
        assert_eq!(places[0].y, rows[1].y, "its first row level with its row");
        assert_eq!(m.hit(area, places[1].x + 10, places[1].y + 5), MenuHit::Item("recent:1".into()));
        assert_eq!(m.hit(area, places[2].x + 10, places[2].y + 5), MenuHit::Inside, "off: nothing");
        assert_eq!(m.hit(area, rows[1].x + 10, rows[1].y + 5), MenuHit::Inside, "its row chooses nothing");
        assert_eq!(m.hover_key(area, rows[1].x + 10, rows[1].y + 5).as_deref(), Some("menu#recent"), "its row lights");
        assert_eq!(m.hover_key(area, places[0].x + 10, places[0].y + 5).as_deref(), Some("menu#recent:0"));
        assert!(!m.point(area, places[0].x + 10, places[0].y + 5), "in it: it stays");
        assert!(m.point(area, rows[2].x + 10, rows[2].y + 5) && m.sub_open.is_none(), "another row closes it");
        m.point(area, rows[1].x + 10, rows[1].y + 5);
        assert!(m.point(area, 700, 500) && m.sub_open.is_none(), "off both closes it");
        assert!(m.rest(area, rows[1].x + 10, rows[1].y + 5, 0.016), "rest opens it too");
        // rows with no id, each only a side menu's: none is asked about by an id they share
        let only_side = |w: &str| MenuItem::new("", w).sub(vec![MenuItem::new("a", "A")]);
        let mut same = Menu::new(vec![only_side("จอ"), only_side("คุณภาพ")], 300, 40);
        let (_, at) = same.places(area);
        assert!(same.point(area, at[0].x + 10, at[0].y + 5) && same.sub_open == Some(0), "it opens");
        assert_eq!(same.hover_key(area, at[0].x + 10, at[0].y + 5), None, "and the other does not light with it");
        // drawn: an arrow on its row, its sheet and its rows
        let mut p = Seen::default();
        draw(&mut p, &m, area, &Theme::default(), &|_| 0.0);
        assert!(p.icons.iter().any(|i| i.0 == "forward-16" && i.1 > rows[1].right() - 30 && i.2 > rows[1].y && i.2 < rows[1].bottom()));
        assert!(p.words.iter().any(|w| w.0 == "เครื่องคิดเลข" && w.1 > side.x));
        // no room at the right: at the left of the paper
        let mut m = Menu::new(items, 790, 40);
        let (paper, rows) = m.places(area);
        m.point(area, rows[1].x + 10, rows[1].y + 5);
        let (side, _) = m.sub_frame(area).unwrap();
        assert_eq!(side.right(), paper.x + 1);
        assert!(side.x >= 0);
    }

    /// From a row to its side menu, as a hand moves: over the edge between them, and across the rows below when it goes to a
    /// lower row of it; a pointer that stops on another row, or goes down the menu, has that row.
    #[test]
    fn the_way_to_a_side_menu_keeps_it_open() {
        use std::time::{Duration, Instant};
        let many = |n: usize| (0..n).map(|i| MenuItem::new(&format!("s{i}"), "แถวย่อย")).collect::<Vec<_>>();
        let items = vec![MenuItem::new("new", "New").sub(many(6)), MenuItem::new("open", "Open").sub(many(5)), MenuItem::new("save", "Save"), MenuItem::new("close", "Close"), MenuItem::new("", "ปิด").off(true).sub(many(2))];
        let area = Rect::new(0, 0, 1000, 700);
        for right in [300, 990] {
            let t0 = Instant::now();
            let mut m = Menu::new(items.clone(), right, 40);
            let (_, rows) = m.places(area);
            let start = (rows[0].x + rows[0].w / 2, rows[0].y + 15);
            assert!(m.point_at(area, start.0, start.1, t0));
            let (side, places) = m.sub_frame(area).unwrap();
            // straight across, a pixel at a time, as slowly as one likes
            let to = places[0].x + places[0].w / 2;
            let step = (to - start.0).signum();
            let mut x = start.0;
            while x != to {
                x += step;
                m.point_at(area, x, start.1, t0 + Duration::from_secs(x.unsigned_abs() as u64));
                assert_eq!(m.sub_open, Some(0), "x {x}, {right}");
            }
            // and to its last row, across Open and Save
            m.point_at(area, start.0, start.1, t0);
            let end = (if step > 0 { side.x + 10 } else { side.right() - 10 }, places[5].y + 10);
            for s in 1..=40 {
                let p = (start.0 + (end.0 - start.0) * s / 40, start.1 + (end.1 - start.1) * s / 40);
                m.point_at(area, p.0, p.1, t0 + Duration::from_millis(10 * s as u64));
                assert_eq!(m.sub_open, Some(0), "step {s}, {right}");
            }
            // stopped on Open on the way: after a moment it is Open's
            m.point_at(area, start.0, start.1, t0);
            m.point_at(area, start.0 + step * 20, rows[1].y + 5, t0);
            assert_eq!(m.sub_open, Some(0));
            assert!(!m.point_at(area, start.0 + step * 20, rows[1].y + 5, t0 + Duration::from_millis(200)));
            assert!(m.point_at(area, start.0 + step * 20, rows[1].y + 5, t0 + Duration::from_millis(260)) && m.sub_open == Some(1));
            // straight down the menu: each row at once; one that is off has no side menu
            m.point_at(area, start.0, start.1, t0);
            m.point_at(area, start.0, rows[1].y + 5, t0);
            assert_eq!(m.sub_open, Some(1), "no wait");
            m.point_at(area, start.0, rows[2].y + 5, t0);
            assert_eq!(m.sub_open, None);
            m.point_at(area, start.0, rows[4].y + 5, t0);
            assert_eq!(m.sub_open, None, "off");
        }
    }

    #[test]
    fn the_keys_go_into_a_side_menu_and_back() {
        let sub = vec![MenuItem::new("project", "Project..."), MenuItem::line(), MenuItem::new("gone", "-").off(true), MenuItem::new("file", "File...")];
        let items = vec![MenuItem::new("save", "Save"), MenuItem::new("", "Open").sub(sub), MenuItem::new("", "Empty").sub(vec![MenuItem::line()])];
        let area = Rect::new(0, 0, 800, 600);
        let mut m = Menu::new(items, 300, 40);
        // the pointer lies still on the first row all the while
        let (_, rows) = m.places(area);
        let still = (rows[0].x + 9, rows[0].y + 9);
        m.point(area, still.0, still.1);
        for (k, lit, open, side) in [(MenuKey::Down, 0, None, None), (MenuKey::Right, 0, None, None), (MenuKey::Down, 1, None, None), (MenuKey::Right, 1, Some(1), Some(0)), (MenuKey::Down, 1, Some(1), Some(3)), (MenuKey::Down, 1, Some(1), Some(0)), (MenuKey::Up, 1, Some(1), Some(3)), (MenuKey::Home, 1, Some(1), Some(0)), (MenuKey::Left, 1, None, None), (MenuKey::Left, 1, None, None), (MenuKey::Enter, 1, Some(1), Some(0))] {
            assert_eq!(m.key(area, k), MenuHit::Inside, "{k:?}");
            assert!(!m.rest(area, still.0, still.1, 0.016), "{k:?}: a still pointer changes nothing");
            assert_eq!((m.lit, m.sub_open, m.sub_lit), (Some(lit), open, side), "{k:?}");
        }
        assert_eq!(m.key(area, MenuKey::End), MenuHit::Inside);
        assert_eq!(m.key(area, MenuKey::Enter), MenuHit::Item("file".into()));
        // the pointer moved: it has the menu again
        m.point(area, still.0 + 1, still.1);
        assert_eq!((m.sub_open, m.sub_lit), (None, None));
        // a side menu with nothing to choose opens and can be left
        m.lit = Some(2);
        m.key(area, MenuKey::Right);
        assert_eq!((m.sub_open, m.sub_lit), (Some(2), None));
        m.key(area, MenuKey::Up);
        assert_eq!((m.sub_open, m.lit), (None, Some(1)));
        // opened by the pointer, entered by the key
        m.lit = None;
        m.point(area, rows[1].x + 9, rows[1].y + 9);
        m.key(area, MenuKey::Right);
        assert_eq!((m.sub_open, m.sub_lit), (Some(1), Some(0)));
    }

    /// A side menu holding a row of pictures (เอกสารไผ่'s สีขีดเส้นใต้: a palette's squares): wide enough for
    /// all of them, and a press on one chooses that one (not the row).
    #[test]
    fn a_side_menu_s_squares_are_chosen_one_by_one() {
        let pic = || crate::Picture::new(18, 18, vec![200; 18 * 18 * 4]);
        let squares: Vec<Card> = (0..10).map(|i| Card { id: format!("ul:{i}"), words: format!("สี {i}"), picture: pic(), chosen: false }).collect();
        let sub = vec![MenuItem::new("ul:auto", "อัตโนมัติ"), MenuItem::cards(squares).class("swatches")];
        let items = vec![MenuItem::new("single", "เส้นเดียว"), MenuItem::new("ul_colour", "สีขีดเส้นใต้").sub(sub)];
        let area = Rect::new(0, 0, 1000, 700);
        let mut m = Menu::new(items, 200, 40);
        let (_, rows) = m.places(area);
        m.point(area, rows[1].x + 10, rows[1].y + 5);
        let (side, places) = m.sub_frame(area).unwrap();
        let cards = m.items[1].sub[1].card_rects(places[1]);
        assert_eq!(cards.len(), 10);
        assert!(cards.iter().all(|c| c.right() <= side.right()), "every square on the sheet: {side:?} {cards:?}");
        assert_eq!(m.hit(area, cards[3].x + 2, cards[3].y + 2), MenuHit::Item("ul:3".into()));
        assert_eq!(m.hit(area, cards[9].x + 2, cards[9].y + 2), MenuHit::Item("ul:9".into()));
        assert_eq!(m.hit(area, places[0].x + 10, places[0].y + 5), MenuHit::Item("ul:auto".into()));
    }

    /// A menu hanging from a top bar's title (Phai Desktop's ไผ่): its top at the title's bottom,
    /// its left at the title's, as wide as asked, lying in the room under the bar (not cut to the
    /// bar's own form); the title's place frosted with the paper as one sheet with its edge on
    /// both sides.
    #[test]
    fn a_menu_hangs_from_its_title_as_one_sheet() {
        let bar = Rect::new(0, 0, 1280, 28);
        let title = Rect::new(6, 0, 58, 28);
        let room = Rect::new(0, 0, 1280, 800);
        let m = Menu::hanging(vec![MenuItem::new("about", "เกี่ยวกับ"), MenuItem::line(), MenuItem::new("lock", "ล็อก")], "start", title, 320, room);
        let (paper, rows) = m.places(bar);
        assert_eq!((paper.x, paper.y, paper.w), (6, 28, 320));
        assert!(paper.h > 28 && rows[2].bottom() <= paper.bottom(), "in the room, not cut to the bar: {paper:?}");
        assert_eq!(m.hit(bar, rows[2].x + 10, rows[2].y + 5), MenuHit::Item("lock".into()));
        let look = MenuLook { radius: 0.0, frost: Some(0.55), edge: Some(0xFF2E_5C46), ..MenuLook::default() };
        let mut p = Seen::default();
        draw_look(&mut p, &m, bar, &Theme::default(), &|_| 0.0, &look);
        assert_eq!(p.frost, vec![paper, Rect::new(6, 0, 58, 29)], "the paper, then the title's place down over the paper's top line");
        assert!(p.fills.iter().any(|(r, c)| *r == Rect::new(6, 0, 1, 29) && *c == 0xFF2E_5C46) && p.fills.iter().any(|(r, _)| *r == Rect::new(63, 0, 1, 29)), "its edges on both sides");
    }

    #[test]
    fn a_tip_is_drawn_under_its_place_over_it_at_the_window_s_foot_and_over_the_form_from_live() {
        #[derive(Default)]
        struct Seen {
            words: Vec<(String, i32, i32)>,
            boxes: Vec<Rect>,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.boxes.push(r);
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, y: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.words.push((s.into(), x, y));
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 6.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn image(&mut self, _: &[u8], _: usize, _: usize, _: Rect) {}
        }
        let area = Rect::new(0, 0, 800, 600);
        let near = Rect::new(100, 100, 60, 20);
        let mut p = Seen::default();
        draw_tip(&mut p, "  รายงานประจำปี  ", near, area, &Theme::LIGHT);
        let w = p.words.iter().find(|w| w.0 == "รายงานประจำปี").expect("its words, trimmed");
        assert!(w.2 > near.bottom(), "under its place: {w:?}");
        let b = *p.boxes.last().unwrap();
        assert!(b.x >= area.x && b.right() <= area.right() && b.y >= near.bottom(), "{b:?}");
        // at the window's foot: over it; at its right edge: kept inside
        let mut p = Seen::default();
        draw_tip(&mut p, "ท้าย", Rect::new(790, 585, 10, 10), area, &Theme::LIGHT);
        let b = *p.boxes.last().unwrap();
        assert!(b.bottom() <= 585 && b.right() <= area.right() - 4, "{b:?}");
        // no words, or only spaces: nothing
        for none in ["", "   "] {
            let mut p = Seen::default();
            draw_tip(&mut p, none, near, area, &Theme::LIGHT);
            assert!(p.words.is_empty() && p.boxes.is_empty());
        }
        // very long words: cut inside 480 px
        let mut p = Seen::default();
        draw_tip(&mut p, &"ก".repeat(400), near, area, &Theme::LIGHT);
        assert!(p.boxes.last().unwrap().w <= 480);
        // Live's tip: drawn over the form by draw_over, none when taken away
        let form = crate::Form { name: "f", title: "", size: [800, 600], controls: &[] };
        let mut live = crate::Live { tip: Some((near, "ไปที่ไฟล์ สรุป.pdf".into())), ..crate::Live::default() };
        let mut p = Seen::default();
        crate::draw_over(&mut p, &form, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "ไปที่ไฟล์ สรุป.pdf"));
        live.tip = None;
        let mut p = Seen::default();
        crate::draw_over(&mut p, &form, area, &live, None);
        assert!(p.words.is_empty());
    }

    /// Word's ระยะขอบ and คอลัมน์ (phai-office's look survey, 2026-12-12): a small picture where the icon goes,
    /// the words beside it and a second line under them; the row as tall as its picture, the menu wide enough.
    #[test]
    fn a_row_with_a_picture_is_as_tall_as_it_and_draws_it_beside_the_words() {
        let pic = Picture::new(40, 52, vec![120u8; 40 * 52 * 4]);
        let items = vec![
            MenuItem::new("m:normal", "ปกติ").picture(pic.clone()).detail("บน 2.54 ซม.  ล่าง 2.54 ซม."),
            MenuItem::new("m:one", "หนึ่ง").picture(Picture::new(30, 20, vec![9u8; 30 * 20 * 4])),
            MenuItem::new("plain", "ระยะขอบแบบกำหนดเอง…"),
        ];
        let m = Menu::from_bar(items, "", Rect::new(100, 20, 80, 30));
        let area = Rect::new(0, 0, 1360, 800);
        let (_, rows) = m.places(area);
        assert!(rows[0].h >= 52 + 10, "as tall as its picture: {}", rows[0].h);
        assert!(rows[1].h >= row(), "never under a row");
        assert_eq!(rows[2].h, row());
        assert_eq!(m.hit(area, rows[0].x + 20, rows[0].y + 20), MenuHit::Item("m:normal".into()));
        #[derive(Default)]
        struct Drawn(Vec<Rect>, Vec<(String, i32)>);
        impl Painter for Drawn {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.1.push((s.to_string(), x));
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn image(&mut self, _: &[u8], _: usize, _: usize, dest: Rect) {
                self.0.push(dest);
            }
        }
        let mut d = Drawn::default();
        draw(&mut d, &m, area, &Theme::default(), &|_| 0.0);
        assert_eq!(d.0.len(), 2, "both pictures");
        let first = d.0[0];
        assert_eq!((first.w, first.h), (40, 52));
        assert!(first.y >= rows[0].y && first.bottom() <= rows[0].bottom(), "inside its row");
        let x_of = |w: &str| d.1.iter().find(|t| t.0 == w).map(|t| t.1).unwrap();
        assert!(x_of("ปกติ") > first.right() && x_of("บน 2.54 ซม.  ล่าง 2.54 ซม.") == x_of("ปกติ"), "words beside it, the second line under them");
        assert!(x_of("หนึ่ง") >= rows[1].x + 10 + 30, "beside a smaller picture too");
    }
}
