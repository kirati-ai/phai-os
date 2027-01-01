//! A list to choose from (a `.phf` `list` or `listbox` in a Phai form): rows one under another,
//! each its picture (from the program: a program's icon) or Phai's icon, its words and a quieter
//! second line. A click or ↑ ↓ Home End chooses a row, lit in the accent; a list longer than its
//! place scrolls (the wheel, or the keys keep the row chosen in view) with a thin bar on the right.
//! The rows are the program's ([`crate::Live::lists`]); which one is chosen is there too.
//!
//! Asked by phai-os (docs/requests.md, ว1): the Windows programs' page of the program centre drew
//! its rows and took their clicks itself because a form could not.
//!
//! Class `compact` (phai-os's request 10, as Windows' Installed apps): thin rows with 24 px
//! pictures; any list's rows may have cells on the right (a version, a date, a size: each column
//! as wide as its widest, its words to the right) and a "…" at the end that opens the row's menu
//! ([`Row::menu`]; the program learns the choice with [`crate::Live::row_choice`]).
//!
//! Grown for phai-os's ไฟล์ (phai-files, 2026-12-07; the owner: "ทำ phai-files ให้เหมือน windows
//! explorer ... ให้เหมือนทุกอย่างเลย", "ทำผ่าน phai studio"), the same list for every program:
//! - **views** ([`List::view`], the program's: a file manager's View menu): rows (with second
//!   lines: Content), icons in a grid at any size (extra large, large, medium), small icons read
//!   across, a list read down in columns, details (a header of [`List::columns`], a click on one
//!   sorts: [`ListHit::Head`]) and tiles;
//! - **many rows chosen** ([`List::marked`]): Ctrl+click adds or takes one, Shift+click and
//!   Shift with the keys choose a run from the anchor, Ctrl+A all, a band dragged over the list
//!   chooses what it touches ([`band`]); [`List::selected`] says which;
//! - **headings** among the rows ([`Row::heading`]: a file manager's side, ปักหมุด, เครื่องนี้),
//!   never chosen; a **meter** under a row's words ([`Row::meter`]: a disk's space used) and a
//!   small **button** at its end ([`Row::action`]: a USB stick's ⏏, [`ListHit::Action`]);
//! - the keys move in two directions in a grid ([`move_key`]: ← → ↑ ↓, Page Up/Down by a page),
//!   and a word typed finds the next row it begins ([`find`]).
//!
//! Only the rows in view are drawn and measured, so a folder of a hundred thousand files draws as
//! fast as one of ten; nothing here grows as the square of the rows.

use std::collections::BTreeSet;

use crate::{fit, Painter, Picture, Rect, Theme};

/// One row: what it is to the program (`id`), its words, its second line, its picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub id: String,
    pub words: String,
    /// A second, quieter line under the words; empty: none.
    pub more: String,
    /// Phai's icon name when it has no picture; empty: none.
    pub icon: String,
    /// A picture from the program (a program's own icon, a photo's small copy), drawn as large as
    /// the view's square for it, its shape kept.
    pub picture: Option<Picture>,
    /// Cells on the right of the row, quieter: a version, a date, a size (in a details view, one a
    /// column after the first: [`List::columns`]).
    pub cells: Vec<String>,
    /// The words of the row's menu, opened by the "…" at its end; none: no "…".
    pub menu: Vec<String>,
    /// A heading among the rows (ปักหมุด, เครื่องนี้): quieter words, never chosen.
    pub heading: bool,
    /// A thin meter under the words, 0 to 1 (a disk's space used); none: no meter.
    pub meter: Option<f32>,
    /// Phai's icon of a small button at the row's end (`eject` on a USB stick); a click on it is
    /// [`ListHit::Action`]. Empty: none.
    pub action: String,
    /// The icon is one of the colour icons (the ribbon's set, `crate::ribbon::icon_names`), drawn
    /// in its own colours: a mail list's flag, attachment and folders (สารไผ่, 2026-12-09).
    pub colour: bool,
    /// The icon is a program's own picture ([`Painter::app_icon`]), as in a dock: a line icon of that name only where the
    /// painter has no picture of it.
    pub program: bool,
    /// How deep the row is in a tree (a details view indents its words 16 a step; 0: not in one).
    /// รากไผ่'s folders, 2026-12-09.
    pub depth: u16,
    /// A tree's row that has rows under it: Some(true) open (▾), Some(false) closed (▸), drawn
    /// before its picture in a details view; a click there is [`ListHit::Fold`]. None: a leaf.
    pub fold: Option<bool>,
    /// A tick box at the row's left in a details view, ticked or not (รากไผ่: the folders to
    /// delete, 2026-12-09); a click on it is [`ListHit::Check`]. None: no box.
    pub check: Option<bool>,
    /// Words found by a search, lit behind them as Outlook's list lights them: byte ranges of
    /// [`Row::words`] and of [`Row::more`] (in order; a range past the words cut to fit is not drawn,
    /// one not on a letter's edge is left out). สารไผ่'s search box, 2026-12-09.
    pub hits: Vec<(usize, usize)>,
    pub more_hits: Vec<(usize, usize)>,
    /// A row that asks to be seen, as Outlook's unread mail: in a rows view its words bold, its
    /// second line in the accent colour, a thin accent bar at its left (สารไผ่, 2026-12-10). How a row
    /// chosen shows is not changed by it (its light).
    pub strong: bool,
    /// Small colour icons at the row's right in a rows view, as Outlook's mail list shows a mail's
    /// attachment, flag and importance: on a two-line row under its cells, on a one-line row before
    /// them; the words make room. At most [`MOST_MARKS`] are drawn.
    pub marks: Vec<String>,
    /// A person's face where the row's icon goes, when it has no picture: the first letter of
    /// these words (a sender's name) on a disc in a colour of its own (the same name, the same
    /// colour), as Outlook's mail list without a photo (สารไผ่, 2026-12-10). Empty: none.
    pub face: String,
    /// Colour icons of small buttons shown at the row's right while the pointer is over it
    /// ([`List::hover`]), in place of its cells, as Outlook's mail list shows ลบ, ธง and อ่านแล้ว
    /// (สารไผ่, 2026-12-10); a press on one is [`ListHit::Tool`]. At most [`MOST_TOOLS`]. Empty: none.
    pub tools: Vec<String>,
    /// Small pills of words on colours, as Outlook's mail list shows a mail's categories: (words, a colour
    /// of [`crate::modern::TILES`] by its name, `red`), drawn left of its marks (on a two-line row on its second
    /// line); the words make room, the pills taking at most half of it, the rest counted in a `+N` pill
    /// (สารไผ่, 2026-12-10). Empty: none.
    pub tags: Vec<(String, String)>,
    /// Small marks on the corner of its picture or icon saying who may do what (phai-os's ไฟล์ไผ่, the owner,
    /// 2026-12-14: "folder + ฟันเฟือง หรือ folder + user หรือ folder + user หลายๆ คน"): icon names (`gear` the
    /// system's, `user` one person's, `people` shared with many, `lock` only to look at), each on a dark disc
    /// at the bottom right, the later to the left of the earlier. At most two are drawn. Empty: none.
    pub badges: Vec<String>,
    /// The font face its words are drawn in, as Windows' Fonts lists each family in its own face
    /// (ฟอนต์ of Phai Desktop, 2026-12-11): a family installed (or given to the painter as a
    /// private face). Empty: the painter's own. A painter that cannot load faces, or a family it
    /// does not have, draws them in its own ([`Painter::text_face`]).
    pub font: String,
}

/// A [`Row::tags`] pill: its height, the room at either end of its words, the gap between pills, its widest
/// and its words' size.
const TAG_H: i32 = 16;
const TAG_PAD: i32 = 6;
const TAG_GAP: i32 = 4;
const TAG_MOST_W: i32 = 96;
const TAG_SIZE: f32 = 10.5;

/// The pills of `tags` that fit in `room`: (words cut to fit, width, colour); those left over as one grey
/// `+N` pill when it fits.
fn tag_pills(p: &mut dyn Painter, tags: &[(String, String)], room: i32) -> Vec<(String, i32, (u8, u8, u8))> {
    let mut out = Vec::new();
    let mut used = 0;
    let pill = |p: &mut dyn Painter, words: &str| {
        let cut = crate::fit(p, words, TAG_SIZE, false, (TAG_MOST_W - 2 * TAG_PAD) as f32);
        let w = p.width(&cut, TAG_SIZE, false).ceil() as i32 + 2 * TAG_PAD;
        (cut, w)
    };
    for (k, (words, colour)) in tags.iter().enumerate() {
        let (cut, w) = pill(p, words);
        let last = k + 1 == tags.len();
        // room for this one, and for a "+N" after it when more follow
        let after = if last { 0 } else { pill(p, &format!("+{}", tags.len() - k - 1)).1 + TAG_GAP };
        if used + w + after > room {
            let (plus, pw) = pill(p, &format!("+{}", tags.len() - k));
            if used + pw <= room {
                out.push((plus, pw, crate::modern::tile_colour("tile-gray")));
            }
            break;
        }
        out.push((cut, w, crate::modern::tile_colour(&format!("tile-{colour}"))));
        used += w + TAG_GAP;
    }
    out
}

/// The room [`Row::tags`]' pills take, their gaps and the gap before the marks included (0: none).
fn pills_width(pills: &[(String, i32, (u8, u8, u8))]) -> i32 {
    if pills.is_empty() {
        0
    } else {
        pills.iter().map(|(_, w, _)| w + TAG_GAP).sum()
    }
}

/// The most [`Row::tools`] a row shows.
pub const MOST_TOOLS: usize = 5;
/// A tool's square and the room it takes.
const TOOL: i32 = 24;
const TOOL_STEP: i32 = 26;

/// The colours of [`Row::face`] discs: deep enough for white letters on a light or dark theme.
pub const FACE_COLOURS: [(u8, u8, u8); 8] = [(0x3E, 0x5C, 0xC9), (0x0E, 0x7C, 0x5F), (0xB4, 0x45, 0x12), (0x7E, 0x45, 0xA6), (0x0F, 0x6E, 0x96), (0xA8, 0x36, 0x5A), (0x55, 0x73, 0x1C), (0x8C, 0x60, 0x0A)];

/// The colour of `name`'s face: one of [`FACE_COLOURS`], by its letters (case and spaces at
/// either end not counted), so a person has the same colour on every row and every day.
pub fn face_colour(name: &str) -> (u8, u8, u8) {
    let mut h: u32 = 0x811C_9DC5;
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        h = (h ^ c as u32).wrapping_mul(0x0100_0193);
    }
    FACE_COLOURS[(h % FACE_COLOURS.len() as u32) as usize]
}

/// The letter of `name`'s face: its first letter or digit alone (a Thai consonant without the
/// vowels and tone marks over and under it: ฝ of ฝ่ายบุคคล), past quotes, brackets and a leading Thai
/// vowel (เ แ โ ใ ไ), a Latin one in capital; "?" when it has none.
pub fn face_letter(name: &str) -> String {
    let first = name.chars().find(|c| c.is_alphanumeric() && !matches!(c, 'เ'..='ไ') && !is_thai_mark(*c));
    first.map_or_else(|| "?".to_string(), |c| c.to_uppercase().collect())
}

/// A Thai vowel or tone mark written over or under its consonant (U+0E31, U+0E34-0E3A, U+0E47-0E4E).
fn is_thai_mark(c: char) -> bool {
    matches!(c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)
}

/// Draws `name`'s face in the square `r`: the disc, the letter in white in its middle.
fn draw_face(p: &mut dyn Painter, r: Rect, name: &str) {
    let c = face_colour(name);
    p.round(r, r.w as f32 / 2.0, &mut |_, _, _| crate::rgba(c.0, c.1, c.2, 255));
    let letter = face_letter(name);
    let size = (r.h as f32 * 0.46).max(8.0);
    let w = p.width(&letter, size, true);
    p.text(&letter, size, r.x + ((r.w as f32 - w) / 2.0).round() as i32, r.y + (r.h as f32 / 2.0 + size * 0.36).round() as i32, (255, 255, 255), true);
}

/// The most [`Row::marks`] drawn on a row.
pub const MOST_MARKS: usize = 4;
/// A mark's size and the room it takes.
const MARK: i32 = 16;
const MARK_STEP: i32 = 20;

impl Row {
    pub fn new(id: impl Into<String>, words: impl Into<String>) -> Row {
        Row { id: id.into(), words: words.into(), ..Row::default() }
    }
    /// A heading among the rows (never chosen).
    pub fn heading(words: impl Into<String>) -> Row {
        Row { words: words.into(), heading: true, ..Row::default() }
    }
    /// With a second line.
    /// Words found by a search in [`Row::words`] (byte ranges), lit behind them.
    pub fn hits(mut self, ranges: Vec<(usize, usize)>) -> Row {
        self.hits = ranges;
        self
    }
    /// Words found by a search in [`Row::more`] (byte ranges), lit behind them.
    pub fn more_hits(mut self, ranges: Vec<(usize, usize)>) -> Row {
        self.more_hits = ranges;
        self
    }
    /// See [`Row::strong`].
    pub fn strong(mut self, on: bool) -> Row {
        self.strong = on;
        self
    }
    /// See [`Row::tags`]: (words, colour name).
    pub fn tags<A: Into<String>, B: Into<String>>(mut self, tags: impl IntoIterator<Item = (A, B)>) -> Row {
        self.tags = tags.into_iter().map(|(a, b)| (a.into(), b.into())).collect();
        self
    }

    /// See [`Row::marks`].
    pub fn marks<S: Into<String>>(mut self, icons: impl IntoIterator<Item = S>) -> Row {
        self.marks = icons.into_iter().map(Into::into).collect();
        self
    }
    pub fn more(mut self, s: impl Into<String>) -> Row {
        self.more = s.into();
        self
    }
    /// With tools shown while the pointer is over it ([`Row::tools`]).
    pub fn tools<S: Into<String>>(mut self, icons: impl IntoIterator<Item = S>) -> Row {
        self.tools = icons.into_iter().map(Into::into).take(MOST_TOOLS).collect();
        self
    }
    /// With `name`'s face where its icon goes ([`Row::face`]).
    pub fn face(mut self, name: impl Into<String>) -> Row {
        self.face = name.into();
        self
    }
    /// With its words drawn in the font face `family` ([`Row::font`]).
    pub fn font(mut self, family: impl Into<String>) -> Row {
        self.font = family.into();
        self
    }
    /// With Phai's icon `name`.
    pub fn icon(mut self, name: impl Into<String>) -> Row {
        self.icon = name.into();
        self
    }
    /// With colour icon `name` (the ribbon's set: `reply`, `flag`, `attach`, `inbox`...), drawn
    /// in its own colours where a row's icon goes.
    pub fn colour_icon(mut self, name: impl Into<String>) -> Row {
        self.icon = name.into();
        self.colour = true;
        self
    }
    /// With program icon `name`: the program's own picture where the painter has it (its dock's), Phai's line icon else.
    pub fn program_icon(mut self, name: impl Into<String>) -> Row {
        self.icon = name.into();
        self.program = true;
        self
    }
    /// With cells on its right (a version, a date, a size).
    pub fn cells<S: Into<String>>(mut self, cells: impl IntoIterator<Item = S>) -> Row {
        self.cells = cells.into_iter().map(Into::into).collect();
        self
    }
    /// With a menu opened by the "…" at its end (`["เปลี่ยนชื่อ", "ถอนโปรแกรม"]`).
    pub fn menu<S: Into<String>>(mut self, words: impl IntoIterator<Item = S>) -> Row {
        self.menu = words.into_iter().map(Into::into).collect();
        self
    }
    /// With a picture (`w` x `h`, R G B A each).
    pub fn picture(mut self, w: usize, h: usize, rgba: impl Into<std::sync::Arc<[u8]>>) -> Row {
        self.picture = Some(Picture::new(w, h, rgba));
        self
    }
    /// With a meter under its words (0 to 1).
    /// A mark on the corner of its picture (see [`Row::badges`]).
    pub fn badge(mut self, icon: impl Into<String>) -> Row {
        self.badges.push(icon.into());
        self
    }
    pub fn meter(mut self, v: f32) -> Row {
        self.meter = Some(v.clamp(0.0, 1.0));
        self
    }
    /// `n` steps deep in a tree (a details view indents it).
    pub fn depth(mut self, n: u16) -> Row {
        self.depth = n;
        self
    }
    /// A tree's row with rows under it, open or closed (its ▾ or ▸ is a [`ListHit::Fold`]).
    pub fn fold(mut self, open: bool) -> Row {
        self.fold = Some(open);
        self
    }
    /// With a tick box at its left, ticked or not (its click is a [`ListHit::Check`]).
    pub fn check(mut self, ticked: bool) -> Row {
        self.check = Some(ticked);
        self
    }
    /// With a small button at its end, Phai's icon `name`.
    pub fn action(mut self, name: impl Into<String>) -> Row {
        self.action = name.into();
        self
    }
}

/// How a list shows its rows: a file manager's views. The program's choice, kept in
/// [`List::view`]; the same rows in each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    /// One under another, as a list always was (with second lines: a file manager's Content).
    #[default]
    Rows,
    /// Pictures `px` square in a grid, the words under each in up to two lines (extra large 192,
    /// large 96, medium 48).
    Icons(i32),
    /// A small picture with its words beside it, in a grid read across (small icons).
    Small,
    /// The same read down, column after column, scrolled across (a file manager's List).
    Columns,
    /// Thin rows under a header of columns ([`List::columns`]): the words, then a column a cell.
    Details,
    /// A 48 px picture with its words, second line and first cell beside it, in a grid.
    Tiles,
    /// Cards `w` x `h` in a line read across, scrolled across: each row's picture as large as
    /// fits (a window's, as a window switcher shows them), or on a faint card its icon large; its
    /// icon small and words under it; the one chosen ringed in the accent (phai-display's Alt+Tab,
    /// 2026-12-09). A place one card high shows one line.
    Cards(i32, i32),
    /// People to choose from, in one line in the middle of the place (a login page's, phai-display,
    /// 2026-12-09): each a round picture (theirs, or the row's icon: `user`), the name under it,
    /// the one chosen on a faint card ringed in the accent. More than fit go on lines below.
    People,
}

/// A column of a details view: its words in the header, how wide (the first takes the rest),
/// and whether its cells sit to the right (sizes).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Column {
    pub words: String,
    pub width: i32,
    pub right: bool,
    /// The row's [`Row::meter`] drawn as a bar behind this column's cell (a folder's share of its
    /// parent), instead of under the row's words.
    pub meter: bool,
    /// The row's [`Row::check`] tick box drawn in this column's cell, in its middle, instead of
    /// beside the row's picture (the owner, 2026-12-09: "ช่องติ๊ก เอาไปไว้หลัง column โฟลเดอร์"):
    /// a click anywhere in the cell ticks. The row's cell for it is left empty.
    pub check: bool,
    /// Its cells are sizes ("14.7 GB", "365.2 KB"), inked by their unit so the large stand out at
    /// a glance (the owner, 2026-12-09: "แสดงเป็น gb, mb, kb", ใส่สีตามหน่วย): TB and GB in the
    /// words' colour and bold, MB in the words' colour, KB and bytes quiet ([`unit_ink`]).
    pub units: bool,
    /// It takes what the others leave in the first column's place (what each program is for, in ศูนย์โปรแกรม: a wide
    /// window gives the room to the long words, not to the names); the first is then as wide as its own width says,
    /// and gives way down to 120 before this one is narrower than its `width`. Several share the room alike.
    pub share: bool,
}

impl Column {
    pub fn new(words: impl Into<String>, width: i32) -> Column {
        Column { words: words.into(), width, right: false, meter: false, check: false, units: false, share: false }
    }
    /// It takes the room the others leave ([`Column::share`]).
    pub fn share(mut self) -> Column {
        self.share = true;
        self
    }
    /// Its cells inked by their unit (sizes).
    pub fn units(mut self) -> Column {
        self.units = true;
        self
    }
    /// The rows' tick boxes in this column.
    pub fn check(mut self) -> Column {
        self.check = true;
        self
    }
    /// The row's meter drawn as a bar behind its cell here.
    pub fn meter(mut self) -> Column {
        self.meter = true;
        self
    }
    /// Its cells to the right (numbers, sizes).
    pub fn right(mut self) -> Column {
        self.right = true;
        self
    }
}

/// A list's rows, the one chosen and the first shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct List {
    pub rows: Vec<Row>,
    /// The row with the keyboard (and, when [`List::marked`] is empty, the one chosen).
    pub chosen: Option<usize>,
    /// The first row shown (in a grid, the first of its line).
    pub top: usize,
    /// Thin rows (the list's class `compact`; the form keeps it so).
    pub compact: bool,
    /// Roomy rows (Outlook's โปร่ง beside แน่น and ปกติ): [`ROOMY`] more room above and below each row's
    /// words, in a rows view and in a details view ([`detail_h`]); a compact list stays compact.
    pub roomy: bool,
    /// How many lines a row's second words take in a rows view (Outlook's ตัวอย่างข้อความ 1, 2 or 3
    /// บรรทัด): wrapped between words (Thai's too, by the painter's breaks), the last cut with "…";
    /// 0 or 1: one line, as always; more than 3 is 3. Every row is as tall as the lines need.
    pub more_lines: u8,
    /// The row under the pointer in a rows view ([`crate::Form::hover_list`] keeps it as the pointer
    /// moves): a row with [`Row::tools`] shows them there, softly lit. None: the pointer is elsewhere.
    pub hover: Option<usize>,
    /// The words' size in pixels in a details view (the control's `font_size`, in points, the
    /// form keeps it so); 0: its own, 13 (the owner, 2026-12-09, รากไผ่: "ลด font size ลงอีก").
    pub font: f32,
    /// How the rows are shown.
    pub view: View,
    /// The rows chosen together (Ctrl, Shift, a band, Ctrl+A); empty: only [`List::chosen`].
    pub marked: BTreeSet<usize>,
    /// Where Shift's run starts (the last row clicked without Shift).
    pub anchor: Option<usize>,
    /// A details view's header: the first column is the words' (it takes what the others leave).
    pub columns: Vec<Column>,
    /// The column the rows are sorted by, and whether from the largest (shown in its header; the
    /// program sorts).
    pub sort: Option<(usize, bool)>,
    /// A band being dragged over the list: where it began and where the pointer is.
    pub band: Option<((i32, i32), (i32, i32))>,
    /// The column last pressed on a row in a details view, its place among [`List::columns`] (a grid's
    /// cell to edit: phai_ui::os's DataGridView); None: none yet, or not a details view.
    pub col: Option<usize>,
    /// In an icons view, how tall its pictures are (a program's template pictured wider than tall:
    /// phai-ui's ListView `set_picture_size`); 0: as tall as they are wide.
    pub picture_h: i32,
}

/// A row's height: 56 when some row has a second line, else 36; in a compact list 44 and 32; a
/// roomy one has [`ROOMY`] more above and below its words.
pub fn row_height(l: &List) -> i32 {
    let extra = (more_lines(l) - 1) * MORE_LINE;
    match (l.rows.iter().any(|r| !r.more.is_empty()), l.compact) {
        (true, false) => 56 + 2 * roomy_pad(l) + extra,
        (false, false) => 36 + 2 * roomy_pad(l),
        (true, true) => 44 + extra,
        (false, true) => 32,
    }
}

/// The most of a row's second words wrapped into lines (the rest is past the "…" anyway).
const MOST_WRAPPED: usize = 4000;

/// The room each line of a row's second words after the first takes ([`List::more_lines`]).
pub const MORE_LINE: i32 = 17;

/// The lines a row's second words take: [`List::more_lines`] kept 1 to 3.
pub fn more_lines(l: &List) -> i32 {
    i32::from(l.more_lines.clamp(1, 3))
}

/// The room a roomy list adds above (and below) each row's words.
pub const ROOMY: i32 = 8;

fn roomy_pad(l: &List) -> i32 {
    if l.roomy && !l.compact {
        ROOMY
    } else {
        0
    }
}

/// The room between two cards of a [`View::Cards`] (the card is in the middle of its cell).
pub const CARD_GAP: i32 = 18;

/// A person of a [`View::People`]: its card, and the room between two.
pub const PERSON_W: i32 = 112;
pub const PERSON_H: i32 = 104;
pub const PERSON_GAP: i32 = 12;

/// The width of the "…" at a row's end.
pub const MORE_W: i32 = 32;
/// A details view's header's height, and its rows'.
pub const HEAD_H: i32 = 30;

/// The height of `l`'s header: a details view's with columns; none without them (a tree, as Windows'
/// TreeView: its rows from the top) or in another view.
pub fn head_h(l: &List) -> i32 {
    if l.view == View::Details && !l.columns.is_empty() {
        HEAD_H
    } else {
        0
    }
}
pub const DETAIL_H: i32 = 28;

/// A details view's row as `l` has it: a roomy list's ([`List::roomy`]) is [`ROOMY`] taller above and below, its
/// pictures 30 px wide in place of 18 (programs by their own icons).
pub fn detail_h(l: &List) -> i32 {
    DETAIL_H + 2 * roomy_pad(l)
}

/// Where a click lands in a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListHit {
    /// On row `i`.
    Row(usize),
    /// On row `i`'s "…" (it has a menu).
    More(usize),
    /// On row `i`'s small button ([`Row::action`]).
    Action(usize),
    /// On column `k`'s header in a details view (sort by it).
    Head(usize),
    /// On the edge at column `k`'s right in the header (drag it to widen the column).
    Edge(usize),
    /// On row `i`'s ▸ or ▾ in a tree ([`Row::fold`]), or anywhere on a heading that folds in a rows
    /// view: the program opens or closes it.
    Fold(usize),
    /// On row `i`'s tick box ([`Row::check`]): the program ticks or unticks it.
    Check(usize),
    /// On tool `k` of row `i` ([`Row::tools`], shown while the pointer is over the row): the program
    /// does it to that row.
    Tool(usize, usize),
}

/// Where a view puts its rows in a place: cells `cw` x `ch` under a header `head` high, `per`
/// cells in a line, `lines` whole lines in view; `down`: the lines are columns (read down).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geo {
    pub r: Rect,
    pub cw: i32,
    pub ch: i32,
    pub head: i32,
    pub per: usize,
    pub lines: usize,
    pub down: bool,
}

/// The cells of a view in the place `r`.
pub fn geo(r: Rect, l: &List) -> Geo {
    let (cw, ch, head, down) = match l.view {
        View::Rows => (r.w, row_height(l), 0, false),
        View::Details => (r.w, detail_h(l), head_h(l), false),
        View::Icons(px) => {
            let px = px.clamp(16, 256);
            ((px + 28).max(96), picture_h(l, px) + 14 + 36, 0, false)
        }
        View::Small => (220, 28, 0, false),
        View::Columns => (240, 28, 0, true),
        View::Tiles => (280, 72, 0, false),
        View::Cards(w, h) => (w.max(40) + CARD_GAP, h.max(30) + 50, 0, true),
        View::People => (PERSON_W + PERSON_GAP, PERSON_H, 0, false),
    };
    let inner_h = (r.h - head).max(1);
    let (per, lines) = match l.view {
        View::Rows | View::Details => (1, (inner_h / ch).max(1) as usize),
        _ if down => ((inner_h / ch).max(1) as usize, (r.w / cw).max(1) as usize),
        // as many as fit in a line, that line in the middle (its cells from the place's left + 4)
        View::People => {
            let per = ((r.w + PERSON_GAP) / cw).max(1) as usize;
            let shown = l.rows.len().clamp(1, per) as i32;
            let w = shown * cw - PERSON_GAP;
            let r = Rect::new(r.x + (r.w - w) / 2 - 4, r.y, w + 4, r.h);
            return Geo { r, cw, ch, head, per, lines: (inner_h / ch).max(1) as usize, down };
        }
        _ => (((r.w - 8) / cw).max(1) as usize, (inner_h / ch).max(1) as usize),
    };
    Geo { r, cw, ch, head, per, lines, down }
}

impl Geo {
    /// How many cells are in view (whole lines).
    pub fn fit(&self) -> usize {
        self.per * self.lines
    }
    /// The place of row `i` when the first shown is `top` (it may be out of view).
    pub fn cell(&self, top: usize, i: usize) -> Rect {
        let line = (i / self.per) as i64 - (top / self.per) as i64;
        let pos = (i % self.per) as i32;
        if self.down {
            Rect::new(self.r.x + line as i32 * self.cw, self.r.y + self.head + pos * self.ch, self.cw, self.ch)
        } else if self.per == 1 && self.cw == self.r.w {
            Rect::new(self.r.x, self.r.y + self.head + line as i32 * self.ch, self.cw, self.ch)
        } else {
            Rect::new(self.r.x + 4 + pos * self.cw, self.r.y + self.head + line as i32 * self.ch, self.cw, self.ch)
        }
    }
    /// The row at (x, y) when the first shown is `top`, if it is a place a row could be.
    fn index(&self, top: usize, x: i32, y: i32) -> Option<usize> {
        if !self.r.contains(x, y) || y < self.r.y + self.head {
            return None;
        }
        let grid = !self.down && !(self.per == 1 && self.cw == self.r.w);
        let (line, pos) = if self.down {
            ((x - self.r.x) / self.cw, (y - self.r.y - self.head) / self.ch)
        } else if !grid {
            ((y - self.r.y - self.head) / self.ch, 0)
        } else {
            if x < self.r.x + 4 {
                return None;
            }
            ((y - self.r.y - self.head) / self.ch, (x - self.r.x - 4) / self.cw)
        };
        if pos as usize >= self.per {
            return None;
        }
        Some((top / self.per + line as usize) * self.per + pos as usize)
    }
}

/// The "…" of a row at `y` (its top) in a list whose rows are `w` wide from `x`.
pub fn more_rect(x: i32, w: i32, y: i32, h: i32) -> Rect {
    Rect::new(x + w - MORE_W - 4, y + (h - 28) / 2, MORE_W, 28)
}

/// The places of row `i`'s tools ([`Row::tools`]) in a rows view in `r`, left to right: squares at the
/// row's right (before its "…" when it has one), on the line its cells are on.
pub fn tool_rects(r: Rect, l: &List, i: usize) -> Vec<Rect> {
    let Some(row) = l.rows.get(i) else { return Vec::new() };
    let n = row.tools.len().min(MOST_TOOLS) as i32;
    if n == 0 {
        return Vec::new();
    }
    let cell = geo(r, l).cell(l.top, i);
    let w = if bar_shown(r, l) { r.w - 8 } else { r.w };
    let right = r.x + w - 8 - if row.menu.is_empty() { 0 } else { MORE_W + 4 };
    let two = l.rows.iter().any(|r| !r.more.is_empty());
    let mid = if !two {
        cell.y + cell.h / 2
    } else if l.compact {
        cell.y + 14
    } else {
        cell.y + roomy_pad(l) + 21
    };
    let start = right - n * TOOL_STEP + (TOOL_STEP - TOOL);
    (0..n).map(|k| Rect::new(start + k * TOOL_STEP, mid - TOOL / 2, TOOL, TOOL)).collect()
}

/// How many rows the place `r` shows whole (in a grid, its whole lines' cells).
pub fn rows_fit(r: Rect, l: &List) -> usize {
    let g = geo(r, l);
    if grouped(l) {
        let (p, _) = places(&g, l);
        let top = line_start(&p, l.top);
        let off = p.get(top).map_or(0, |q| q.y);
        return (top..p.len()).take_while(|&i| p[i].bottom() - off <= r.h).count();
    }
    g.fit()
}

/// An icons view's pictures' height for pictures `px` wide ([`List::picture_h`]).
fn picture_h(l: &List, px: i32) -> i32 {
    if l.picture_h > 0 {
        l.picture_h.clamp(8, 256)
    } else {
        px
    }
}

/// A heading's line in a grid with headings ([`grouped`]).
pub const GROUP_H: i32 = 36;

/// Whether `l` is a grid with headings among its rows (phai-ui's ListView with groups, as Windows' ListView
/// shows them in its icons views): each heading then has a line of its own across the list, [`GROUP_H`]
/// tall, and the cells after it begin a new line. The rows keep their numbers; a heading is never chosen.
pub fn grouped(l: &List) -> bool {
    matches!(l.view, View::Icons(_) | View::Small | View::Tiles) && l.rows.iter().any(|r| r.heading)
}

/// Where each row of a grouped grid in `g` goes, from the top of all its rows (not scrolled; x as on
/// the screen), and how tall they are together. One pass over the rows: nothing grows as their square.
fn places(g: &Geo, l: &List) -> (Vec<Rect>, i32) {
    let mut out = Vec::with_capacity(l.rows.len());
    let (mut y, mut col) = (0, 0usize);
    for row in &l.rows {
        if row.heading {
            if col > 0 {
                y += g.ch;
                col = 0;
            }
            out.push(Rect::new(g.r.x, y, g.r.w, GROUP_H));
            y += GROUP_H;
        } else {
            out.push(Rect::new(g.r.x + 4 + col as i32 * g.cw, y, g.cw, g.ch));
            col += 1;
            if col >= g.per {
                col = 0;
                y += g.ch;
            }
        }
    }
    if col > 0 {
        y += g.ch;
    }
    (out, y)
}

/// The rows that begin a line of a grouped grid (each heading, and the first cell of each line), in order.
fn line_starts(p: &[Rect]) -> Vec<usize> {
    (0..p.len()).filter(|&i| i == 0 || p[i].y != p[i - 1].y).collect()
}

/// The row that begins the line row `i` is on (the first row shown is always one).
fn line_start(p: &[Rect], i: usize) -> usize {
    let mut k = i.min(p.len().saturating_sub(1));
    while k > 0 && p[k - 1].y == p[k].y {
        k -= 1;
    }
    k
}

/// The most a grouped grid may scroll: the first line from which the rest fits `inner` high.
fn grouped_last_top(p: &[Rect], total: i32, inner: i32) -> usize {
    let starts = line_starts(p);
    starts.iter().copied().find(|&i| total - p[i].y <= inner).or(starts.last().copied()).unwrap_or(0)
}

/// Rows `l.top`.. of a grouped grid in `g` as they are on the screen, while they are in the place.
fn grouped_in_view(g: &Geo, l: &List) -> (Vec<Rect>, Vec<(usize, Rect)>) {
    let (p, _) = places(g, l);
    let top = line_start(&p, l.top);
    let off = p.get(top).map_or(0, |q| q.y);
    let shown = (top..p.len()).take_while(|&i| p[i].y - off < g.r.h).map(|i| (i, Rect::new(p[i].x, g.r.y + p[i].y - off, p[i].w, p[i].h))).collect();
    (p, shown)
}

/// The row of a grouped grid on the nearest line above (`down` false) or below row `from`: the one
/// most over or under it; `from` itself at an end; the first row that is not a heading when none is
/// chosen.
fn line_item(p: &[Rect], l: &List, from: Option<usize>, down: bool) -> Option<usize> {
    let items = || (0..p.len()).filter(|&i| !l.rows[i].heading);
    let Some(f) = from.filter(|f| *f < p.len()) else { return items().next() };
    let here = p[f];
    let beyond = |i: &usize| if down { p[*i].y > here.y } else { p[*i].y < here.y };
    let line = if down { items().filter(beyond).map(|i| p[i].y).min() } else { items().filter(beyond).map(|i| p[i].y).max() };
    let Some(line) = line else { return Some(f) };
    items().filter(|i| p[*i].y == line).min_by_key(|i| (p[*i].x - here.x).abs())
}

impl List {
    pub fn new(rows: Vec<Row>) -> List {
        List { rows, ..List::default() }
    }

    /// The row chosen, if any.
    pub fn chosen_row(&self) -> Option<&Row> {
        self.rows.get(self.chosen?)
    }

    /// Whether row `i` is chosen (one of the marked, or the chosen when none are marked).
    pub fn is_chosen(&self, i: usize) -> bool {
        if self.marked.is_empty() {
            self.chosen == Some(i)
        } else {
            self.marked.contains(&i)
        }
    }

    /// The rows chosen, in order.
    pub fn selected(&self) -> Vec<usize> {
        if self.marked.is_empty() {
            self.chosen.filter(|&i| i < self.rows.len()).into_iter().collect()
        } else {
            self.marked.iter().copied().filter(|&i| i < self.rows.len()).collect()
        }
    }

    /// New rows (a folder read again): the choice kept on the rows with the same ids; the view,
    /// header and sort kept; scrolled to stay in range.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        let ids: std::collections::HashSet<String> = self.selected().iter().map(|&i| self.rows[i].id.clone()).collect();
        let chosen_id = self.chosen_row().map(|r| r.id.clone());
        let mut marked = BTreeSet::new();
        let mut chosen = None;
        for (i, r) in rows.iter().enumerate() {
            if !r.heading && ids.contains(&r.id) {
                marked.insert(i);
            }
            if chosen.is_none() && chosen_id.as_deref() == Some(r.id.as_str()) {
                chosen = Some(i);
            }
        }
        if marked.len() <= 1 {
            marked.clear();
        }
        self.rows = rows;
        self.marked = marked;
        self.chosen = chosen;
        self.anchor = chosen;
        self.band = None;
        self.top = self.top.min(self.rows.len().saturating_sub(1));
    }

    /// A click on row `i`: alone it is the one chosen; with Ctrl it is added or taken away; with
    /// Shift the run from the anchor to it is chosen. A heading is never chosen.
    pub fn click(&mut self, i: usize, ctrl: bool, shift: bool) {
        if self.rows.get(i).is_none_or(|r| r.heading) {
            return;
        }
        if shift {
            let a = self.anchor.or(self.chosen).unwrap_or(i);
            if !ctrl {
                self.marked.clear();
            }
            self.mark_run(a, i);
            self.anchor = Some(a);
            self.chosen = Some(i);
        } else if ctrl {
            if self.marked.is_empty() {
                if let Some(c) = self.chosen {
                    self.marked.insert(c);
                }
            }
            if !self.marked.remove(&i) {
                self.marked.insert(i);
            }
            self.chosen = Some(i);
            self.anchor = Some(i);
        } else {
            self.marked.clear();
            self.chosen = Some(i);
            self.anchor = Some(i);
        }
    }

    /// Every row chosen (Ctrl+A), headings apart.
    pub fn choose_all(&mut self) {
        self.marked = (0..self.rows.len()).filter(|&i| !self.rows[i].heading).collect();
        if self.chosen.is_none() {
            self.chosen = self.marked.first().copied();
        }
    }

    /// Nothing chosen.
    pub fn choose_none(&mut self) {
        self.marked.clear();
        self.chosen = None;
        self.anchor = None;
    }

    fn mark_run(&mut self, a: usize, b: usize) {
        let (lo, hi) = (a.min(b), a.max(b));
        for k in lo..=hi.min(self.rows.len().saturating_sub(1)) {
            if !self.rows[k].heading {
                self.marked.insert(k);
            }
        }
    }

    /// Scrolls so the row chosen is in view in a place showing `fit` rows.
    pub fn keep_in_view(&mut self, fit: usize) {
        let fit = fit.max(1);
        if let Some(c) = self.chosen {
            if c < self.top {
                self.top = c;
            } else if c >= self.top + fit {
                self.top = c + 1 - fit;
            }
        }
        self.top = self.top.min(self.rows.len().saturating_sub(fit));
    }

    /// Scrolls `by` rows (down when positive), never past either end.
    pub fn scroll(&mut self, by: i32, fit: usize) {
        let last = self.rows.len().saturating_sub(fit.max(1)) as i32;
        self.top = (self.top as i32 + by).clamp(0, last.max(0)) as usize;
    }
}

/// The first row shown of the last page: the most a list may scroll in `g`.
fn last_top(g: &Geo, n: usize) -> usize {
    let lines = n.div_ceil(g.per);
    lines.saturating_sub(g.lines) * g.per
}

/// Scrolls the list in the place `r` by `lines` of its lines (rows; in a grid its lines of
/// cells; read down, its columns), never past either end.
pub fn scroll_in(r: Rect, l: &mut List, lines: i32) {
    let g = geo(r, l);
    if grouped(l) {
        let (p, total) = places(&g, l);
        let starts = line_starts(&p);
        let at = starts.iter().rposition(|&s| s <= l.top).unwrap_or(0) as i64;
        let last_top = grouped_last_top(&p, total, r.h);
        let last = starts.iter().position(|&s| s == last_top).unwrap_or(0) as i64;
        l.top = starts.get((at + lines as i64).clamp(0, last.max(0)) as usize).copied().unwrap_or(0);
        return;
    }
    let top_line = (l.top / g.per) as i64 + lines as i64;
    let last = (last_top(&g, l.rows.len()) / g.per) as i64;
    l.top = top_line.clamp(0, last.max(0)) as usize * g.per;
}

/// Scrolls the list in `r` so the row chosen is in view, a whole line at a time.
pub fn keep_chosen_in_view(r: Rect, l: &mut List) {
    let g = geo(r, l);
    if grouped(l) {
        let (p, total) = places(&g, l);
        let starts = line_starts(&p);
        let last = starts.iter().position(|&s| s == grouped_last_top(&p, total, r.h)).unwrap_or(0);
        let mut k = starts.iter().rposition(|&s| s <= l.top).unwrap_or(0);
        if let Some(c) = l.chosen.filter(|c| *c < p.len()) {
            let line = starts.iter().rposition(|&s| s <= c).unwrap_or(0);
            if line < k {
                // up to its line, and the heading over it when it is its group's first line
                k = line;
                if k > 0 && l.rows[starts[k - 1]].heading {
                    k -= 1;
                }
            } else {
                while k < line && p[c].bottom() - p[starts[k]].y > r.h {
                    k += 1;
                }
            }
        }
        l.top = starts.get(k.min(last)).copied().unwrap_or(0);
        return;
    }
    if let Some(c) = l.chosen {
        let (line, top) = (c / g.per, l.top / g.per);
        if line < top {
            l.top = line * g.per;
        } else if line >= top + g.lines {
            l.top = (line + 1 - g.lines) * g.per;
        }
    }
    l.top = (l.top / g.per * g.per).min(last_top(&g, l.rows.len()));
}

/// The row at (x, y) in the list's place `r`, if any.
pub fn hit(r: Rect, l: &List, x: i32, y: i32) -> Option<usize> {
    let g = geo(r, l);
    if grouped(l) {
        if !r.contains(x, y) {
            return None;
        }
        return grouped_in_view(&g, l).1.into_iter().find(|(_, c)| c.contains(x, y)).map(|(i, _)| i);
    }
    let i = g.index(l.top, x, y)?;
    (i < l.rows.len()).then_some(i)
}

/// The place of a row's small button (its action) in its cell `c`, the rows `w` wide.
pub fn action_rect(c: Rect, w: i32) -> Rect {
    Rect::new(c.x + w - 30, c.y + (c.h - 24) / 2, 24, 24)
}

/// The header's columns in a details view in `r`: each column's place (the first takes what the
/// others leave, or those that [`Column::share`] do). Columns wider together than the list are cut at its right edge (one past it: no width), so
/// nothing of them is drawn outside it.
pub fn column_rects(r: Rect, l: &List) -> Vec<Rect> {
    let w = r.w - if bar_shown(r, l) { 8 } else { 0 };
    let fixed: i32 = l.columns.iter().skip(1).map(|c| c.width.max(40)).sum();
    let mut first = (w - fixed).max(120);
    let sharing = l.columns.iter().skip(1).filter(|c| c.share).count() as i32;
    let mut more = 0;
    if sharing > 0 {
        let own = l.columns[0].width.max(120);
        more = (first - own).max(0) / sharing;
        first = first.min(own);
    }
    let end = r.x + w.max(0);
    let mut x = r.x;
    l.columns
        .iter()
        .enumerate()
        .map(|(k, c)| {
            let cw = if k == 0 { first } else { c.width.max(40) + if c.share { more } else { 0 } };
            let at = x.min(end);
            let out = Rect::new(at, r.y, (x + cw).min(end) - at, HEAD_H);
            x += cw;
            out
        })
        .collect()
}

fn bar_shown(r: Rect, l: &List) -> bool {
    let g = geo(r, l);
    if grouped(l) {
        return places(&g, l).1 > r.h;
    }
    l.rows.len().div_ceil(g.per) > g.lines
}

/// Where (x, y) lands in the list's place `r`: a header, a row, a row's "…" or its button.
pub fn hit_part(r: Rect, l: &List, x: i32, y: i32) -> Option<ListHit> {
    if l.view == View::Details && r.contains(x, y) && y < r.y + head_h(l) {
        let cols = column_rects(r, l);
        for (k, c) in cols.iter().enumerate() {
            if (x - c.right()).abs() <= 3 && k + 1 < cols.len() {
                return Some(ListHit::Edge(k));
            }
        }
        return cols.iter().position(|c| c.contains(x, y)).map(ListHit::Head);
    }
    let i = hit(r, l, x, y)?;
    if l.view == View::Details {
        let cell = geo(r, l).cell(l.top, i);
        let first = column_rects(r, l).first().copied().unwrap_or(cell);
        let parts = tree_parts(l, &l.rows[i], cell, first);
        let in_column = column_rects(r, l).iter().zip(&l.columns).any(|(c, col)| col.check && x >= c.x && x < c.right());
        if l.rows[i].check.is_some() && (in_column || (!check_column(l) && parts.check.grow(3).contains(x, y))) {
            return Some(ListHit::Check(i));
        }
        if l.rows[i].fold.is_some() && parts.fold.grow(3).contains(x, y) {
            return Some(ListHit::Fold(i));
        }
    }
    if l.view == View::Rows {
        // a heading that folds: a press anywhere on it opens or closes its group (the row is not chosen)
        if l.rows[i].heading && l.rows[i].fold.is_some() {
            return Some(ListHit::Fold(i));
        }
        let g = geo(r, l);
        let cell = g.cell(l.top, i);
        let w = if bar_shown(r, l) { r.w - 8 } else { r.w };
        if !l.rows[i].menu.is_empty() && more_rect(r.x, w, cell.y, cell.h).contains(x, y) {
            return Some(ListHit::More(i));
        }
        if !l.rows[i].action.is_empty() && action_rect(cell, w).contains(x, y) {
            return Some(ListHit::Action(i));
        }
        // a tool of the row the pointer is over (they are shown only there)
        if l.hover == Some(i) {
            if let Some(k) = tool_rects(r, l, i).iter().position(|t| t.contains(x, y)) {
                return Some(ListHit::Tool(i, k));
            }
        }
    }
    Some(ListHit::Row(i))
}

/// The id a row's menu item `k` has in [`crate::Menu`]: the list's id, the row's id and `k`,
/// apart with a character no words hold (read back with [`crate::Live::row_choice`]).
pub fn menu_id(list: &str, row: &str, k: usize) -> String {
    format!("\u{1f}{list}\u{1f}{row}\u{1f}{k}")
}

/// A row-menu item's id read back: the list's id, the row's id, the item's place.
pub fn parse_menu_id(id: &str) -> Option<(&str, &str, usize)> {
    let mut it = id.strip_prefix('\u{1f}')?.split('\u{1f}');
    let (list, row, k) = (it.next()?, it.next()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some((list, row, k))
}

/// A key for the list: ↑ ↓ Home End PageUp-like moves choose a row. True when the key is the
/// list's (even when the choice stays, at an end); the program learns the choice from `chosen`.
pub fn key(l: &mut List, k: crate::EditKey, fit: usize) -> bool {
    use crate::EditKey as K;
    if l.rows.is_empty() {
        return matches!(k, K::Up | K::Down | K::Home | K::End);
    }
    let last = l.rows.len() - 1;
    l.chosen = Some(match (k, l.chosen) {
        (K::Down, None) | (K::Up, None) | (K::Home, _) => 0,
        (K::Down, Some(i)) => (i + 1).min(last),
        (K::Up, Some(i)) => i.saturating_sub(1),
        (K::End, _) => last,
        _ => return false,
    });
    l.keep_in_view(fit);
    true
}

/// The keys a list moves by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Ctrl+A.
    All,
}

/// A key of a list's own, in any view: the arrows move the one chosen (in a grid ← → along a
/// line, ↑ ↓ a line; read down, ↑ ↓ along a column and ← → a column), Home End to the ends, Page
/// Up and Page Down a page; with `shift` the run from the anchor is chosen, else the choice is
/// that one alone; Ctrl+A chooses all. Headings are stepped over. True when the key is the list's
/// (← → are not, in a list of rows).
pub fn move_key(r: Rect, l: &mut List, k: ListKey, shift: bool) -> bool {
    if k == ListKey::All {
        l.choose_all();
        return true;
    }
    let g = geo(r, l);
    let rows_only = matches!(l.view, View::Rows | View::Details);
    if rows_only && matches!(k, ListKey::Left | ListKey::Right) {
        return false;
    }
    let n = l.rows.len();
    if n == 0 {
        return true;
    }
    let per = g.per as i64;
    let page = g.fit().max(1) as i64;
    let step: i64 = match k {
        ListKey::Left => if g.down { -per } else { -1 },
        ListKey::Right => if g.down { per } else { 1 },
        ListKey::Up => if g.down { -1 } else { -per },
        ListKey::Down => if g.down { 1 } else { per },
        ListKey::PageUp => -page,
        ListKey::PageDown => page,
        ListKey::Home | ListKey::End | ListKey::All => 0,
    };
    let from = l.chosen;
    // a grid with headings: ↑ ↓ to the nearest line that way, the cell most over or under; a page is
    // as many lines as fit
    if grouped(l) && matches!(k, ListKey::Up | ListKey::Down | ListKey::PageUp | ListKey::PageDown) {
        let (p, _) = places(&g, l);
        let down = matches!(k, ListKey::Down | ListKey::PageDown);
        let times = if matches!(k, ListKey::PageUp | ListKey::PageDown) { g.lines.max(1) } else { 1 };
        let mut at = from.filter(|f| *f < n && !l.rows[*f].heading);
        if at.is_none() {
            at = line_item(&p, l, None, down);
        } else {
            for _ in 0..times {
                at = line_item(&p, l, at, down);
            }
        }
        let Some(to) = at else { return true };
        choose_moved(r, l, from, to, shift);
        return true;
    }
    let mut to: i64 = match (k, from) {
        (ListKey::Home, _) => 0,
        (ListKey::End, _) => n as i64 - 1,
        (_, None) => 0,
        (_, Some(i)) => (i as i64 + step).clamp(0, n as i64 - 1),
    };
    // step over headings the way the key went
    let dir: i64 = if step < 0 || k == ListKey::End { -1 } else { 1 };
    while (0..n as i64).contains(&to) && l.rows[to as usize].heading {
        to += dir;
    }
    if !(0..n as i64).contains(&to) {
        to = from.map(|f| f as i64).unwrap_or(0).clamp(0, n as i64 - 1);
        if l.rows[to as usize].heading {
            return true;
        }
    }
    choose_moved(r, l, from, to as usize, shift);
    true
}

/// Row `to` chosen by a key from `from`: with `shift` the run from the anchor, else it alone; kept in view.
fn choose_moved(r: Rect, l: &mut List, from: Option<usize>, to: usize, shift: bool) {
    l.marked.clear();
    if shift {
        let a = l.anchor.or(from).unwrap_or(to);
        l.mark_run(a, to);
        l.anchor = Some(a);
    } else {
        l.anchor = Some(to);
    }
    l.chosen = Some(to);
    keep_chosen_in_view(r, l);
}

/// The next row (after the one chosen, round to the first) whose words begin with `typed`, letters
/// of any case: a file manager's typing to jump to a name. None: no row does.
pub fn find(l: &List, typed: &str) -> Option<usize> {
    if typed.is_empty() || l.rows.is_empty() {
        return None;
    }
    let t = typed.to_lowercase();
    let n = l.rows.len();
    // the same letter again goes to the next row with it; more letters may stay on the one chosen
    let start = match l.chosen {
        Some(c) if typed.chars().count() == 1 => c + 1,
        Some(c) => c,
        None => 0,
    };
    (0..n).map(|k| (start + k) % n).find(|&i| !l.rows[i].heading && l.rows[i].words.to_lowercase().starts_with(&t))
}

/// A band dragged from `a` to `b` over the list in `r`: the rows in view it touches are chosen
/// (with `keep`, those chosen before stay: Ctrl held). The band is kept, to be drawn.
pub fn band(r: Rect, l: &mut List, a: (i32, i32), b: (i32, i32), keep: &BTreeSet<usize>) {
    l.band = Some((a, b));
    let g = geo(r, l);
    let br = Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs().max(1), (a.1 - b.1).abs().max(1));
    let mut marked = keep.clone();
    for (i, c) in in_view(&g, l) {
        if l.rows[i].heading {
            continue;
        }
        let c = shape_of(l.view, c);
        if c.x < br.right() && br.x < c.right() && c.y < br.bottom() && br.y < c.bottom() {
            marked.insert(i);
        }
    }
    l.chosen = marked.iter().next_back().copied();
    l.marked = marked;
}

/// The rows in view in `g` from `l.top`, each with its cell on the screen (a grid with headings: its
/// lines as [`grouped`] lays them out).
fn in_view(g: &Geo, l: &List) -> Vec<(usize, Rect)> {
    if grouped(l) {
        return grouped_in_view(g, l).1;
    }
    let end = (l.top + g.fit()).min(l.rows.len());
    (l.top..end).map(|i| (i, g.cell(l.top, i))).collect()
}

/// The part of a row's cell that a band must touch to choose it (a grid's cell is mostly air).
fn shape_of(view: View, c: Rect) -> Rect {
    match view {
        View::Icons(_) => c.grow(-6),
        View::Details | View::Rows => Rect::new(c.x, c.y + 2, c.w.min(360), c.h - 4),
        _ => c.grow(-2),
    }
}

/// Where a picture `w` x `h` goes in `r`: as large as fits, its shape kept, in the middle.
pub fn fit_in(w: usize, h: usize, r: Rect) -> Rect {
    if w == 0 || h == 0 || r.w <= 0 || r.h <= 0 {
        return Rect::new(r.x, r.y, 0, 0);
    }
    let k = (r.w as f32 / w as f32).min(r.h as f32 / h as f32);
    let (dw, dh) = (((w as f32 * k).round() as i32).max(1), ((h as f32 * k).round() as i32).max(1));
    Rect::new(r.x + (r.w - dw) / 2, r.y + (r.h - dh) / 2, dw, dh)
}

/// A row's picture, or its icon, in the square `sq`, with its badges; false when it has neither.
fn draw_picture(p: &mut dyn Painter, row: &Row, sq: Rect, on: bool, t: &Theme) -> bool {
    let drawn = draw_picture_only(p, row, sq, on, t);
    if drawn {
        draw_badges(p, &row.badges, sq);
    }
    drawn
}

/// The marks on a picture's corner: each a dark disc ringed light with its icon in white, at the
/// square's bottom right, about nine twentieths of its side (never under 14 pixels), its icon a little
/// over half of it so the rim and the icon stay apart.
pub fn draw_badges(p: &mut dyn Painter, badges: &[String], sq: Rect) {
    let d = (sq.w.min(sq.h) * 9 / 20).max(14);
    for (k, name) in badges.iter().take(2).enumerate() {
        let x = sq.right() - d - k as i32 * (d * 4 / 5);
        let disc = Rect::new(x, sq.bottom() - d, d, d);
        p.round(disc, d as f32 / 2.0, &mut |_, _, e| if e > -1.0 { crate::rgba(236, 246, 240, 255) } else { crate::rgba(20, 44, 34, 245) });
        let i = (d * 11 / 20).max(8);
        p.icon_sized(name, Rect::new(disc.x + (d - i) / 2, disc.y + (d - i) / 2, i, i), (255, 255, 255));
    }
}

fn draw_picture_only(p: &mut dyn Painter, row: &Row, sq: Rect, on: bool, t: &Theme) -> bool {
    if let Some(pic) = &row.picture {
        p.image(&pic.rgba, pic.w, pic.h, fit_in(pic.w, pic.h, sq));
        true
    } else if !row.icon.is_empty() && row.colour {
        let side = sq.w.min(sq.h).min(32);
        crate::ribbon::draw_icon(p, &row.icon, sq.x + (sq.w - side) / 2, sq.y + (sq.h - side) / 2, side, t.text, false);
        true
    } else if !row.icon.is_empty() && row.program {
        let side = sq.w.min(sq.h);
        p.app_icon(&row.icon, Rect::new(sq.x + (sq.w - side) / 2, sq.y + (sq.h - side) / 2, side, side), if on { t.accent } else { t.text });
        true
    } else if !row.icon.is_empty() {
        let c = if on { t.accent } else { t.text };
        if sq.w <= 18 {
            p.icon(&format!("{}-16", row.icon), sq.x + (sq.w - 16) / 2, sq.y + (sq.h - 16) / 2, c);
        } else if sq.w <= 26 {
            p.icon(&row.icon, sq.x + (sq.w - 24) / 2, sq.y + (sq.h - 24) / 2, c);
        } else {
            p.icon_sized(&row.icon, sq, c);
        }
        true
    } else {
        false
    }
}

/// A list of class `desktop` in a grid of icons (`View::Icons(px)`): icons on a desktop itself, on
/// the wallpaper (Phai Desktop's, lifted from phai-display's `draw_desk_icons`; the owner,
/// 2026-12-02: "แสดง icon ที่หน้า desktop เลย", "icon ไม่ต้องใส่กรอบมา"). No band behind the one chosen
/// and no frame: each row's colour icon ([`Painter::app_icon_lit`]: its soft shadow, or its glow
/// under the pointer), up to 18 % larger and 6 higher as its spring `lit(i)` goes from 0 to 1, its
/// words under it in up to two lines as the icons view has them (a long name goes on, not cut;
/// the second ends in "…" when there is more), each with a dark shadow so they read on any
/// picture. In the other views it is drawn as any list.
pub fn draw_desktop(p: &mut dyn Painter, r: Rect, l: &List, lit: &dyn Fn(usize) -> f32, t: &Theme) {
    let View::Icons(px) = l.view else {
        return draw(p, r, l, false, "", t);
    };
    let base = px.clamp(16, 256);
    let g = geo(r, l);
    p.clip(Some(r));
    let end = (l.top + g.fit() + g.per).min(l.rows.len());
    for i in l.top..end {
        let row = &l.rows[i];
        let c = g.cell(l.top, i);
        let k = lit(i);
        let k = if k.is_finite() { k.clamp(0.0, 1.5) } else { 0.0 };
        let side = (base as f32 * (1.0 + 0.36 * k)).round() as i32;
        let sq = Rect::new(c.x + (c.w - side) / 2, c.y + 8 - (side - base) / 2 - (k * 6.0) as i32, side, side);
        if let Some(pic) = &row.picture {
            p.image(&pic.rgba, pic.w, pic.h, fit_in(pic.w, pic.h, sq));
        } else if !row.icon.is_empty() {
            p.app_icon_lit(&row.icon, sq, if k > 0.05 { t.accent } else { t.text }, k > 0.05);
        }
        let size = 12.0;
        let room = (c.w - 4) as f32;
        let lines = crate::edit::wrap(p, &row.words, size, room);
        let mut y = c.y + 8 + base + 17;
        for (n, (a, b)) in lines.iter().copied().enumerate().take(2) {
            let s = if n == 1 { &row.words[a..] } else { &row.words[a..b] };
            let s = fit(p, s.trim(), size, false, room);
            let w = p.width(&s, size, false) as i32;
            let x = c.x + (c.w - w) / 2;
            p.text(&s, size, x + 1, y + 1, (0, 10, 5), false);
            p.text(&s, size, x, y, t.text, false);
            y += 17;
        }
    }
    p.clip(None);
}

/// The light behind a row chosen (stronger while the list has the keyboard).
/// The words found lit behind `drawn` (the words as drawn: `whole` itself, or a cut of it ending in
/// "…"), its letters starting at `x`, their baseline `base`: the theme's accent, softly. Ranges past
/// the cut, empty, reversed or not on a letter's edge are left out; at most 64 (a page of hits draws
/// quickly).
fn draw_hits(p: &mut dyn Painter, (drawn, whole): (&str, &str), hits: &[(usize, usize)], (x, base): (i32, i32), (size, bold): (f32, bool), t: &Theme) {
    if hits.is_empty() || drawn.is_empty() {
        return;
    }
    let kept = if drawn == whole { drawn.len() } else { drawn.strip_suffix('…').map_or(0, str::len) };
    let a = t.accent;
    for &(from, to) in hits.iter().take(64) {
        let to = to.min(kept);
        if from >= to || !drawn.is_char_boundary(from) || !drawn.is_char_boundary(to) {
            continue;
        }
        let x0 = x + p.width(&drawn[..from], size, bold).round() as i32;
        let x1 = x + p.width(&drawn[..to], size, bold).round() as i32;
        let top = base - (size * 0.98).round() as i32;
        let r = Rect::new(x0 - 1, top, (x1 - x0 + 2).max(2), (size * 1.32).round() as i32);
        p.round(r, 3.0, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, 96));
    }
}

/// A group's heading in a grid with headings ([`grouped`]): its words bold in the accent, a faint line after
/// them to the list's right, as Windows' ListView shows its groups.
fn draw_group_heading(p: &mut dyn Painter, c: Rect, words: &str, t: &Theme) {
    let size = 13.5;
    let s = fit(p, words, size, true, (c.w - 24).max(0) as f32);
    let w = p.width(&s, size, true).ceil() as i32;
    p.text(&s, size, c.x + 8, c.y + 24, t.accent, true);
    let (x0, x1) = (c.x + 8 + w + 10, c.right() - 12);
    if x1 > x0 {
        p.fill(Rect::new(x0, c.y + 19, x1 - x0, 1), crate::rgba(t.rim.0, t.rim.1, t.rim.2, 40));
    }
}

fn light(p: &mut dyn Painter, r: Rect, radius: f32, focused: bool, t: &Theme) {
    let a = t.accent;
    p.round(r, radius, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, if focused { 80 } else { 50 }));
}

/// Draws the list in `r`: the rows that fit from `top`, the one chosen lit (stronger while the
/// list has the keyboard), and a thin bar when there are more rows than fit. With no rows, `empty`
/// (the control's words: what to say when there is nothing) quietly.
pub fn draw(p: &mut dyn Painter, r: Rect, l: &List, focused: bool, empty: &str, t: &Theme) {
    if head_h(l) > 0 {
        draw_head(p, r, l, t);
    }
    if l.rows.is_empty() {
        if !empty.is_empty() {
            let s = fit(p, empty, 14.0, false, r.w as f32);
            let y = r.y + head_h(l);
            p.text(&s, 14.0, r.x + 4, y + 24, t.dim, false);
        }
        return;
    }
    match l.view {
        View::Rows => draw_rows(p, r, l, focused, t),
        _ => draw_cells(p, r, l, focused, t),
    }
    if let Some((a, b)) = l.band {
        let br = Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
        if br.w > 0 && br.h > 0 {
            let ac = t.accent;
            p.round(br, 2.0, &mut |_, _, d| if d > -1.2 { crate::rgba(ac.0, ac.1, ac.2, 200) } else { crate::rgba(ac.0, ac.1, ac.2, 46) });
        }
    }
    if l.view != View::Rows {
        draw_bar(p, r, l, t);
    }
}

/// The thin bar: where the rows shown are among all of them (along the bottom when the list is
/// read down and scrolls across).
fn draw_bar(p: &mut dyn Painter, r: Rect, l: &List, t: &Theme) {
    let g = geo(r, l);
    if grouped(l) {
        // where the place's top is among all the lines' height
        let (pl, total) = places(&g, l);
        if total <= r.h {
            return;
        }
        let off = pl.get(line_start(&pl, l.top)).map_or(0, |q| q.y) as f32;
        let track = Rect::new(r.right() - 4, r.y + 2, 3, r.h - 4);
        let th = ((track.h as f32 * r.h as f32 / total as f32) as i32).max(16).min(track.h);
        let ty = track.y + ((track.h - th) as f32 * (off / (total - r.h) as f32).min(1.0)) as i32;
        p.round(Rect::new(track.x, ty, track.w, th), 1.5, &mut |_, _, _| t.lit(90));
        return;
    }
    let lines = l.rows.len().div_ceil(g.per);
    if lines <= g.lines {
        return;
    }
    let (n, shown, at) = (lines as f32, g.lines as f32, (l.top / g.per) as f32);
    if g.down {
        let track = Rect::new(r.x + 2, r.bottom() - 4, r.w - 4, 3);
        let tw = ((track.w as f32 * shown / n) as i32).max(16).min(track.w);
        let tx = track.x + ((track.w - tw) as f32 * at / (n - shown).max(1.0)) as i32;
        p.round(Rect::new(tx, track.y, tw, track.h), 1.5, &mut |_, _, _| t.lit(90));
    } else {
        let track = Rect::new(r.right() - 4, r.y + g.head + 2, 3, r.h - g.head - 4);
        let th = ((track.h as f32 * shown / n) as i32).max(16).min(track.h);
        let ty = track.y + ((track.h - th) as f32 * at / (n - shown).max(1.0)) as i32;
        p.round(Rect::new(track.x, ty, track.w, th), 1.5, &mut |_, _, _| t.lit(90));
    }
}

/// A details view's header: each column's words, the one sorted by with its arrow, thin lines
/// between them and under the header.
fn draw_head(p: &mut dyn Painter, r: Rect, l: &List, t: &Theme) {
    let cols = column_rects(r, l);
    let line = crate::rgba(t.rim.0, t.rim.1, t.rim.2, 36);
    for (k, (c, col)) in cols.iter().zip(&l.columns).enumerate() {
        // cut at the list's edge to less than its words' room: not drawn
        if c.w < 24 {
            continue;
        }
        let hs = (words_size(l) - 1.0).min(12.0);
        let words = fit(p, &col.words, hs, false, (c.w - 26) as f32);
        let ww = p.width(&words, hs, false) as i32;
        let x = if col.right { c.right() - 12 - ww } else { c.x + 10 };
        p.text(&words, hs, x, c.y + 19, t.dim, false);
        if let Some((_, down)) = l.sort.filter(|s| s.0 == k) {
            // a small arrow: up when from the smallest, down when from the largest
            let ax = if col.right { x - 12 } else { x + ww + 6 };
            let ac = t.accent;
            for row in 0..4 {
                let half = if down { 3 - row } else { row };
                p.fill(Rect::new(ax + 3 - half, c.y + 12 + row, half * 2 + 1, 1), crate::rgba(ac.0, ac.1, ac.2, 255));
            }
        }
        if k + 1 < cols.len() {
            p.fill(Rect::new(c.right() - 1, c.y + 7, 1, c.h - 14), line);
        }
    }
    p.fill(Rect::new(r.x, r.y + HEAD_H - 1, r.w, 1), line);
}

/// Every view but rows: each cell of the lines in view, the last partly (inside the list's place:
/// a painter that cannot clip draws whole lines only).
fn draw_cells(p: &mut dyn Painter, r: Rect, l: &List, focused: bool, t: &Theme) {
    let g = geo(r, l);
    let body = Rect::new(r.x, r.y + g.head, r.w, r.h - g.head);
    p.clip(Some(body));
    let grouped = grouped(l);
    // the lines in view and the next, partly
    let cells: Vec<(usize, Rect)> = if grouped {
        grouped_in_view(&g, l).1
    } else {
        let end = (l.top + g.fit() + g.per).min(l.rows.len());
        (l.top..end).map(|i| (i, g.cell(l.top, i))).collect()
    };
    let cols = if l.view == View::Details { column_rects(r, l) } else { Vec::new() };
    let bar = bar_shown(r, l);
    let (tree, boxes) = if l.view == View::Details { tree_and_boxes(l) } else { (false, false) };
    for (i, c) in cells {
        let row = &l.rows[i];
        let on = l.is_chosen(i);
        if grouped && row.heading {
            draw_group_heading(p, c, &row.words, t);
            continue;
        }
        match l.view {
            View::Icons(px) => {
                let px = px.clamp(16, 256);
                let ph = picture_h(l, px);
                if on {
                    light(p, c.grow(-2), 10.0, focused, t);
                }
                // a picture as wide as the view's and as tall as its pictures are; an icon in a square
                let sq = if row.picture.is_some() {
                    Rect::new(c.x + (c.w - px) / 2, c.y + 6, px, ph)
                } else {
                    let side = px.min(ph);
                    Rect::new(c.x + (c.w - side) / 2, c.y + 6 + (ph - side) / 2, side, side)
                };
                draw_picture(p, row, sq, on, t);
                // the words under it, in up to two lines, each in the middle (the second ends in
                // "…" when there is more)
                let size = if px >= 64 { 13.0 } else { 12.5 };
                let room = (c.w - 10) as f32;
                let lines = crate::edit::wrap(p, &row.words, size, room);
                let mut y = c.y + 6 + ph + 6 + 13;
                for (n, (a, b)) in lines.iter().copied().enumerate().take(2) {
                    let s = if n == 1 { &row.words[a..] } else { &row.words[a..b] };
                    let s = fit(p, s.trim_end(), size, false, room);
                    let w = p.width(&s, size, false) as i32;
                    p.text(&s, size, c.x + (c.w - w) / 2, y, t.text, false);
                    y += 17;
                }
            }
            View::People => draw_person(p, Rect::new(c.x, c.y, PERSON_W, PERSON_H), row, on, t),
            View::Small | View::Columns => {
                if on {
                    light(p, Rect::new(c.x, c.y + 1, c.w - 6, c.h - 2), 7.0, focused, t);
                }
                let sq = Rect::new(c.x + 6, c.y + (c.h - 18) / 2, 18, 18);
                let x = if draw_picture(p, row, sq, on, t) { c.x + 30 } else { c.x + 8 };
                let s = fit(p, &row.words, 13.0, false, (c.right() - 10 - x) as f32);
                p.text(&s, 13.0, x, c.y + 19, t.text, false);
            }
            View::Tiles => {
                if on {
                    light(p, c.grow(-3), 10.0, focused, t);
                }
                let sq = Rect::new(c.x + 10, c.y + (c.h - 48) / 2, 48, 48);
                draw_picture(p, row, sq, on, t);
                let x = c.x + 68;
                let room = (c.right() - 10 - x) as f32;
                let s = fit(p, &row.words, 13.5, false, room);
                p.text(&s, 13.5, x, c.y + 24, t.text, false);
                for (n, s) in [row.more.as_str(), row.cells.first().map(String::as_str).unwrap_or("")].iter().enumerate() {
                    let s = fit(p, s, 12.0, false, room);
                    p.text(&s, 12.0, x, c.y + 42 + n as i32 * 16, t.dim, false);
                }
            }
            View::Cards(w, h) => {
                let slot = Rect::new(c.x + CARD_GAP / 2, c.y + 8, w.max(40), h.max(30));
                if on {
                    let a = t.accent;
                    p.round(slot.grow(6), 12.0, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, if focused { 60 } else { 40 }));
                    p.round(slot.grow(6), 12.0, &mut |_, _, d| if d > -2.5 { crate::rgba(a.0, a.1, a.2, 255) } else { 0 });
                }
                match &row.picture {
                    Some(pic) if pic.w > 0 && pic.h > 0 && pic.rgba.len() >= pic.w * pic.h * 4 => p.image(&pic.rgba, pic.w, pic.h, fit_in(pic.w, pic.h, slot)),
                    // no picture (a window minimized before it was seen): its icon large on a faint card
                    _ => {
                        p.round(slot, 8.0, &mut |_, _, _| crate::rgba(255, 255, 255, 14));
                        let side = 64.min(slot.w).min(slot.h);
                        if !row.icon.is_empty() {
                            p.app_icon(&row.icon, Rect::new(slot.x + (slot.w - side) / 2, slot.y + (slot.h - side) / 2, side, side), t.dim);
                        }
                    }
                }
                let mut x = slot.x + 2;
                if !row.icon.is_empty() {
                    p.app_icon(&row.icon, Rect::new(slot.x + 2, slot.bottom() + 12, 18, 18), if on { t.accent } else { t.dim });
                    x += 24;
                }
                let s = fit(p, &row.words, 12.0, false, (slot.right() - x) as f32);
                p.text(&s, 12.0, x, slot.bottom() + 25, if on { t.text } else { t.dim }, false);
            }
            View::Details | View::Rows => {
                let w = if bar { c.w - 8 } else { c.w };
                if row.heading && row.fold.is_none() {
                    // a heading among a details view's rows: across all its columns, as a grid's
                    let (h, foot) = (c.h, c.y + c.h - 9);
                    let s = fit(p, &row.words, 13.5, true, (w - 24).max(0) as f32);
                    let ww = p.width(&s, 13.5, true).ceil() as i32;
                    p.text(&s, 13.5, c.x + 8, foot, t.accent, true);
                    if w - ww - 30 > 0 {
                        p.fill(Rect::new(c.x + 18 + ww, c.y + h - 14, w - ww - 30, 1), crate::rgba(t.rim.0, t.rim.1, t.rim.2, 40));
                    }
                    continue;
                }
                // the words' foot and the picture's square in a row of any height
                let (foot, side) = (c.y + c.h / 2 + 5, if c.h >= DETAIL_H + 2 * ROOMY { 30 } else { 18 });
                if row.check == Some(true) {
                    // a ticked row stands out whether chosen or not (the owner, 2026-12-09:
                    // "ถ้าติ๊กแล้ว ก็ให้สี rows นั้นเปลี่ยน"): a warm wash, under the light of the chosen
                    p.round(Rect::new(c.x, c.y + 1, w, c.h - 2), 7.0, &mut |_, _, _| ticked_wash());
                }
                if on {
                    light(p, Rect::new(c.x, c.y + 1, w, c.h - 2), 7.0, focused, t);
                }
                let first = cols.first().copied().unwrap_or(Rect::new(c.x, c.y, w, c.h));
                // a tree's row: indented, its ▸ or ▾, its tick box, then the picture
                let parts = tree_parts_as(tree, boxes, row, c, first);
                if let Some(open) = row.fold {
                    draw_fold(p, parts.fold, open, t);
                }
                if let (Some(ticked), false) = (row.check, check_column(l)) {
                    draw_check(p, parts.check, ticked, t);
                }
                let left = parts.left;
                let sq = Rect::new(left + 8, c.y + (c.h - side) / 2, side, side);
                let x = if draw_picture(p, row, sq, on, t) { left + side + 14 } else { left + 10 };
                let size = words_size(l);
                let s = fit(p, &row.words, size, false, (first.right() - 8 - x) as f32);
                p.text(&s, size, x, foot, t.text, false);
                for (k, (cr, col)) in cols.iter().zip(&l.columns).enumerate().skip(1) {
                    if let (true, Some(v)) = (col.meter, row.meter) {
                        // the share as a bar behind the cell, from its left
                        let track = Rect::new(cr.x + 4, c.y + 4, cr.w - 8, c.h - 8);
                        // a sizes column's bar in its unit's colour ([`unit_hue`]), else the accent
                        let a = row.cells.get(k - 1).filter(|_| col.units).map_or(t.accent, |cell| unit_hue(cell, t));
                        p.round(track, 4.0, &mut |_, _, _| t.lit(18));
                        let bw = (track.w as f32 * v.clamp(0.0, 1.0)).round() as i32;
                        if bw > 0 {
                            p.round(Rect::new(track.x, track.y, bw, track.h), 4.0, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, 110));
                        }
                    }
                    if col.check {
                        if let Some(ticked) = row.check {
                            draw_check(p, Rect::new(cr.x + (cr.w - 16) / 2, c.y + (c.h - 16) / 2, 16, 16), ticked, t);
                        }
                        continue;
                    }
                    let Some(cell) = row.cells.get(k - 1).filter(|_| cr.w >= 24) else { continue };
                    let ink = if col.units { unit_ink(cell, t) } else { t.dim };
                    let size = words_size(l) - 0.5;
                    let s = fit(p, cell, size, false, (cr.w - 20) as f32);
                    let cw = p.width(&s, size, false) as i32;
                    let x = if col.right { cr.right() - 12 - cw } else { cr.x + 10 };
                    p.text(&s, size, x, foot, ink, false);
                }
            }
        }
    }
    p.clip(None);
}

/// Where the parts of a details row's first cell are: its ▸ or ▾, its tick box, and where its
/// picture and words begin (`left`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeParts {
    pub fold: Rect,
    pub check: Rect,
    pub left: i32,
}

/// A details row's parts in its cell `c` (`first`: the first column): indented 16 a step after
/// its ▸ or ▾ when the list is a tree, then its tick box right beside the fold (the owner,
/// 2026-12-09: "เอาปุ่มติ๊ก ไปไว้ถัดจาก folder"), the room for one kept in every row when any row
/// has one so pictures line up; the indent stops where the words would have no room left.
pub fn tree_parts(l: &List, row: &Row, c: Rect, first: Rect) -> TreeParts {
    let (tree, boxes) = tree_and_boxes(l);
    tree_parts_as(tree, boxes, row, c, first)
}

/// Whether `l` is a tree (a row folds or is indented) and has tick boxes beside its pictures: looked at
/// once for all the rows drawn, never once a row (a tree of a hundred thousand rows).
fn tree_and_boxes(l: &List) -> (bool, bool) {
    (l.rows.iter().any(|r| r.fold.is_some() || r.depth > 0), !check_column(l) && l.rows.iter().any(|r| r.check.is_some()))
}

fn tree_parts_as(tree: bool, boxes: bool, row: &Row, c: Rect, first: Rect) -> TreeParts {
    let fold = fold_rect(c, row.depth);
    let mut left = if tree { fold.right() + 2 } else { c.x };
    left = left.min(first.right() - 60 - if boxes { 22 } else { 0 }).max(c.x);
    let check = Rect::new(left + 6, c.y + (c.h - 16) / 2, 16, 16);
    if boxes {
        left += 22;
    }
    TreeParts { fold, check, left }
}

/// How a size's words are inked by their unit, none bold (the owner, 2026-12-09: "ไม่ต้อง
/// bold"): TB and GB the words' colour, MB halfway to the quiet colour, KB, bytes and anything
/// else quiet.
pub fn unit_ink(cell: &str, t: &Theme) -> crate::Rgb {
    let u = cell.trim_end().rsplit(' ').next().unwrap_or("").to_ascii_uppercase();
    let mid = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
    match u.as_str() {
        "TB" | "GB" => t.text,
        "MB" => (mid(t.text.0, t.dim.0), mid(t.text.1, t.dim.1), mid(t.text.2, t.dim.2)),
        _ => t.dim,
    }
}

/// The colour of a sizes column's bar by its unit, so the large show at a glance as a picture
/// (the owner, 2026-12-09: "แสดงสี เป็น graphics ด้วย"): TB and GB coral, MB amber, KB and less
/// the theme's accent.
pub fn unit_hue(cell: &str, t: &Theme) -> crate::Rgb {
    let u = cell.trim_end().rsplit(' ').next().unwrap_or("").to_ascii_uppercase();
    match u.as_str() {
        "TB" | "GB" => (232, 96, 76),
        "MB" => (240, 168, 48),
        _ => t.accent,
    }
}

/// A details view's words' size: the list's [`List::font`], else 13; never under 8.
pub fn words_size(l: &List) -> f32 {
    if l.font > 0.0 { l.font.max(8.0) } else { 13.0 }
}

/// The wash behind a ticked row: warm, seen on light and dark themes alike.
pub fn ticked_wash() -> u32 {
    crate::rgba(245, 158, 50, 60)
}

/// Whether a details list has a column of tick boxes ([`Column::check`]).
fn check_column(l: &List) -> bool {
    l.view == View::Details && l.columns.iter().any(|c| c.check)
}

/// A tick box in `r`: a rim in the words' quiet colour; ticked, filled in the accent with a white
/// tick drawn in lines (as a checkbox's).
fn draw_check(p: &mut dyn Painter, r: Rect, ticked: bool, t: &Theme) {
    let (a, d) = (t.accent, t.dim);
    if ticked {
        p.round(r, 3.5, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, 255));
        let white = crate::rgba(255, 255, 255, 255);
        // the short stroke down, then the long one up
        for k in 0..4 {
            p.fill(Rect::new(r.x + 3 + k, r.y + 7 + k, 2, 2), white);
        }
        for k in 0..7 {
            p.fill(Rect::new(r.x + 6 + k, r.y + 9 - k, 2, 2), white);
        }
    } else {
        p.round(r, 3.5, &mut |_, _, dist| if dist > -1.5 { crate::rgba(d.0, d.1, d.2, 220) } else { 0 });
    }
}

/// Where a tree row's ▸ or ▾ is in its cell `c`, `depth` steps in (16 a step).
pub fn fold_rect(c: Rect, depth: u16) -> Rect {
    Rect::new(c.x + 6 + depth as i32 * 16, c.y + (c.h - 12) / 2, 12, 12)
}

/// A folding heading's ▸ or ▾ in a rows view: at the row's left, beside the heading's words (whose
/// foot is `h - 9` down the row).
pub fn heading_fold_rect(x: i32, y: i32, h: i32) -> Rect {
    Rect::new(x + 6, y + h - 9 - 12, 12, 12)
}

/// A tree row's ▸ (closed) or ▾ (open) in `r`, in the words' quiet colour.
fn draw_fold(p: &mut dyn Painter, r: Rect, open: bool, t: &Theme) {
    let d = t.dim;
    let ink = crate::rgba(d.0, d.1, d.2, 255);
    for k in 0..5 {
        let half = 4 - k;
        if open {
            // ▾: rows narrowing downward
            p.fill(Rect::new(r.x + 6 - half, r.y + 4 + k, half * 2 + 1, 1), ink);
        } else {
            // ▸: columns narrowing rightward
            p.fill(Rect::new(r.x + 4 + k, r.y + 6 - half, 1, half * 2 + 1), ink);
        }
    }
}

/// A person in its card `r` ([`View::People`], lifted from phai-display's login page; made
/// prettier at the owner's word, 2026-12-13: "ปุ่มเลือก user ปรับให้สวยๆ หน่อยสิ"): a round picture 60
/// across standing on its soft shadow, a drop of the accent lit from above (theirs, or the row's
/// icon in white), the name on a frosted pill so it reads over any wallpaper, light or dark (cut with
/// "…" when long: not a first letter, as Phai's loopless Thai ร alone reads as a Latin s). The one
/// chosen (`on`): a ring of the accent around the drop with a gap, the drop whole, its name bold;
/// the others a little quieter. No box around it: the ring says it.
fn draw_person(p: &mut dyn Painter, r: Rect, row: &Row, on: bool, t: &Theme) {
    let a = t.accent;
    let mix = |k: f32, to: u8| ((a.0 as f32 + (to as f32 - a.0 as f32) * k) as u8, (a.1 as f32 + (to as f32 - a.1 as f32) * k) as u8, (a.2 as f32 + (to as f32 - a.2 as f32) * k) as u8);
    const D: i32 = 60;
    let disc = Rect::new(r.x + (r.w - D) / 2, r.y + 6, D, D);
    // its shadow, soft, a little under it
    p.round(Rect::new(disc.x - 3, disc.y + 2, D + 6, D + 6), (D + 6) as f32 / 2.0, &mut |_, _, d| crate::rgba(0, 0, 0, ((-d / 7.0).clamp(0.0, 1.0) * if on { 70.0 } else { 45.0 }) as u8));
    // the chosen one's ring, a gap of 3 from the drop
    if on {
        p.round(disc.grow(6), (D + 12) as f32 / 2.0, &mut |_, _, d| if d > -3.0 { crate::rgba(a.0, a.1, a.2, 255) } else { 0 });
    }
    // the drop: lighter at the top, deeper at the bottom, a bright rim above fading round
    let (top, bottom) = (mix(0.30, 255), mix(0.35, 0));
    let alpha = if on { 250.0 } else { 205.0 };
    p.round(disc, D as f32 / 2.0, &mut |_, y, d| {
        let k = ((y - disc.y) as f32 / D as f32).clamp(0.0, 1.0);
        let c = |u: u8, v: u8| (u as f32 + (v as f32 - u as f32) * k) as u8;
        if d > -1.5 {
            let lit = (1.0 - k) * 200.0 + 40.0;
            crate::rgba(255, 255, 255, lit as u8)
        } else {
            crate::rgba(c(top.0, bottom.0), c(top.1, bottom.1), c(top.2, bottom.2), alpha as u8)
        }
    });
    match &row.picture {
        Some(pic) if pic.w > 0 && pic.h > 0 && pic.rgba.len() >= pic.w * pic.h * 4 => p.image(&pic.rgba, pic.w, pic.h, fit_in(pic.w, pic.h, disc.grow(-6))),
        _ => p.icon_sized(if row.icon.is_empty() { "user" } else { &row.icon }, Rect::new(disc.x + 15, disc.y + 15, 30, 30), (255, 255, 255)),
    }
    // the name on its pill
    let s = fit(p, &row.words, 13.0, on, (r.w - 20) as f32);
    let w = p.width(&s, 13.0, on) as i32;
    let pill = Rect::new(r.x + (r.w - w - 20) / 2, r.y + 78, w + 20, 23);
    let m = t.menu;
    p.round(pill, 11.5, &mut |_, _, d| if d > -1.2 { crate::rgba(t.rim.0, t.rim.1, t.rim.2, if on { 120 } else { 70 }) } else { crate::rgba(m.0, m.1, m.2, if on { 200 } else { 150 }) });
    p.text(&s, 13.0, pill.x + 10, pill.y + 16, if on { t.text } else { t.dim }, on);
}

/// The rows view, one under another (a list as it always was, with headings, meters and buttons).
fn draw_rows(p: &mut dyn Painter, r: Rect, l: &List, focused: bool, t: &Theme) {
    let h = row_height(l);
    let two = l.rows.iter().any(|r| !r.more.is_empty());
    let compact = l.compact;
    let pad = roomy_pad(l);
    let fit_n = rows_fit(r, l);
    let bar = l.rows.len() > fit_n;
    let w = if bar { r.w - 8 } else { r.w };
    // the cells' columns, from the right: each as wide as its widest among the rows shown, after
    // the "…" (or a row's button) when any row has one
    const CELL: f32 = 12.0;
    let shown = || l.rows.iter().skip(l.top).take(fit_n);
    let columns = shown().map(|r| r.cells.len()).max().unwrap_or(0);
    let mut widths = vec![0i32; columns];
    for row in shown() {
        for (k, c) in row.cells.iter().enumerate() {
            widths[k] = widths[k].max(p.width(c, CELL, false).ceil() as i32);
        }
    }
    let more = shown().any(|r| !r.menu.is_empty() || !r.action.is_empty());
    // a two-line list with marks has its cells on the first line, the marks under them (Outlook's)
    let cells_up = two && shown().any(|r| !r.marks.is_empty());
    let mut right = r.x + w - 8 - if more { MORE_W + 4 } else { 0 };
    let mut col_right = vec![0i32; columns];
    for k in (0..columns).rev() {
        col_right[k] = right;
        right -= widths[k] + 20;
    }
    let words_end = if columns > 0 { right + 12 } else { right };
    for (i, row) in l.rows.iter().enumerate().skip(l.top).take(fit_n) {
        let y = r.y + (i - l.top) as i32 * h;
        if row.heading {
            // a heading: small quiet words near the row's foot; a group that folds (สารไผ่'s groups by
            // date, as Outlook's) has its ▾ or ▸ before them
            let mut x = r.x + 8;
            if let Some(open) = row.fold {
                draw_fold(p, heading_fold_rect(r.x, y, h), open, t);
                x += 16;
            }
            let s = fit(p, &row.words, 11.5, false, (r.x + w - 8 - x) as f32);
            p.text(&s, 11.5, x, y + h - 9, t.dim, false);
            continue;
        }
        let on = l.is_chosen(i);
        let tooled = l.hover == Some(i) && !row.tools.is_empty();
        if on {
            light(p, Rect::new(r.x, y + 2, w, h - 4), 10.0, focused, t);
        } else if tooled {
            // the row the pointer is over, softly lit
            let a = t.accent;
            p.round(Rect::new(r.x, y + 2, w, h - 4), 10.0, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, 22));
        }
        let (side, inset) = if compact { (24, 10) } else if two { (36, 10) } else { (20, 8) };
        let square = Rect::new(r.x + 8, y + (h - side) / 2, side, side);
        let mut x = r.x + 8;
        if let Some(pic) = &row.picture {
            p.image(&pic.rgba, pic.w, pic.h, fit_in(pic.w, pic.h, square));
            x += side + inset;
        } else if !row.face.is_empty() {
            draw_face(p, square, &row.face);
            x += side + inset;
        } else if !row.icon.is_empty() && row.colour {
            // a colour icon: 20 in a compact row, 24 in a two-line one, 16 otherwise
            let px = if compact { 20 } else if two { 24 } else { 16 };
            crate::ribbon::draw_icon(p, &row.icon, square.x + (side - px) / 2, square.y + (side - px) / 2, px, t.text, false);
            x += side + inset;
        } else if !row.icon.is_empty() && row.program {
            // a program's picture: 32 in a two-line row, else the room there is
            let px = if two { 32 } else { side };
            p.app_icon(&row.icon, Rect::new(square.x + (side - px) / 2, square.y + (side - px) / 2, px, px), if on { t.accent } else { t.text });
            x += side + inset;
        } else if !row.icon.is_empty() {
            if compact {
                p.icon(&row.icon, square.x, square.y, if on { t.accent } else { t.text });
            } else if two {
                p.icon(&row.icon, square.x + 6, square.y + 6, if on { t.accent } else { t.text });
            } else {
                p.icon(&format!("{}-16", row.icon), square.x + 2, square.y + 2, if on { t.accent } else { t.text });
            }
            x += side + inset;
        }
        // its marks: under the cells on a two-line row (the second line makes room), before them on a
        // one-line row (the words make room)
        let n_marks = row.marks.len().min(MOST_MARKS) as i32;
        let marks_w = n_marks * MARK_STEP;
        // its tags left of the marks, in at most half the line the words have left
        let pills = if row.tags.is_empty() { Vec::new() } else { tag_pills(p, &row.tags, (words_end - x - marks_w) / 2) };
        let tags_w = pills_width(&pills);
        let (room, more_room) = if two { ((words_end - x) as f32, (words_end - x - marks_w - tags_w) as f32) } else { ((words_end - x - marks_w - tags_w) as f32, (words_end - x) as f32) };
        let right = if two { r.x + w - 8 - if more { MORE_W + 4 } else { 0 } } else { words_end - 4 };
        if n_marks > 0 {
            let my = if two { (if compact { y + 35 } else { y + pad + 45 }) - 13 } else { y + (h - MARK) / 2 };
            for (k, icon) in row.marks.iter().take(MOST_MARKS).enumerate() {
                let mx = right - marks_w + k as i32 * MARK_STEP + (MARK_STEP - MARK);
                crate::ribbon::draw_icon(p, icon, mx, my, MARK, t.text, false);
            }
        }
        if !pills.is_empty() {
            let ty = if two { (if compact { y + 35 } else { y + pad + 45 }) - 13 + (MARK - TAG_H) / 2 } else { y + (h - TAG_H) / 2 };
            let mut tx = right - marks_w - tags_w + if n_marks > 0 { 0 } else { TAG_GAP };
            for (words, pw, c) in &pills {
                let c = *c;
                p.round(Rect::new(tx, ty, *pw, TAG_H), TAG_H as f32 / 2.0, &mut |_, _, _| crate::rgba(c.0, c.1, c.2, 255));
                // dark words on a light colour (yellow), white on the others
                let light = c.0 as u32 * 299 + c.1 as u32 * 587 + c.2 as u32 * 114 > 160_000;
                let ink = if light { (0x1f, 0x29, 0x37) } else { (255, 255, 255) };
                p.text(words, TAG_SIZE, tx + TAG_PAD, ty + TAG_H - 4, ink, false);
                tx += pw + TAG_GAP;
            }
        }
        // the row chosen shows by its light, its words plain (the owner: "font ก้ไม่ต้องเอา bold ด้วย");
        // a strong row (unread mail) is bold with an accent bar, chosen or not
        let size = if two && !compact { 15.0 } else { 14.0 };
        let bold = row.strong;
        if bold {
            let a = t.accent;
            p.round(Rect::new(r.x + 1, y + 6, 3, (h - 12).max(4)), 1.5, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, 255));
        }
        // a row in its own face (a font list): its words measured and drawn in that face
        let face = if bold { "" } else { row.font.as_str() };
        let words = crate::fit_face(p, face, &row.words, size, bold, room);
        // a meter under the words lifts them a little
        let lift = if row.meter.is_some() && !two { 4 } else { 0 };
        if two {
            let (wb, mb) = if compact { (y + 19, y + 35) } else { (y + pad + 26, y + pad + 45) };
            if face.is_empty() {
                draw_hits(p, (&words, &row.words), &row.hits, (x, wb), (size, bold), t);
                p.text(&words, size, x, wb, t.text, bold);
            } else {
                p.text_face(face, &words, size, x, wb, t.text, false);
            }
            let ink = if bold { t.accent } else { t.dim };
            let lines = more_lines(l) as usize;
            if lines <= 1 {
                let more = fit(p, &row.more, 12.0, false, more_room);
                draw_hits(p, (&more, &row.more), &row.more_hits, (x, mb), (12.0, false), t);
                p.text(&more, 12.0, x, mb, ink, false);
            } else {
                // wrapped between words; the last line shown takes the rest, cut with "…"
                // (only the head of very long words is wrapped: three lines never need more)
                let mut end = row.more.len().min(MOST_WRAPPED);
                while !row.more.is_char_boundary(end) {
                    end -= 1;
                }
                let text = &row.more[..end];
                let spans = crate::edit::wrap(p, text, 12.0, more_room);
                let more_after = spans.len() > lines || end < row.more.len();
                for (k, &(from, to)) in spans.iter().take(lines).enumerate() {
                    let rest = &text[from..];
                    let (drawn, whole) = if k + 1 == lines && more_after { (fit(p, rest, 12.0, false, more_room), rest) } else { (text[from..to].to_string(), &text[from..to]) };
                    let hits: Vec<(usize, usize)> = row.more_hits.iter().filter(|h| h.1 > from).map(|h| (h.0.saturating_sub(from), h.1 - from)).collect();
                    let base = mb + k as i32 * MORE_LINE;
                    draw_hits(p, (&drawn, whole), &hits, (x, base), (12.0, false), t);
                    p.text(&drawn, 12.0, x, base, ink, false);
                }
            }
        } else {
            let base = y + (h as f32 / 2.0 + 14.0 * 0.42).round() as i32 - lift;
            if face.is_empty() {
                draw_hits(p, (&words, &row.words), &row.hits, (x, base), (14.0, bold), t);
                p.text(&words, 14.0, x, base, t.text, bold);
            } else {
                p.text_face(face, &words, 14.0, x, base, t.text, false);
            }
        }
        if let Some(v) = row.meter {
            let track = Rect::new(x, y + h - 8, (words_end - x - 4).max(10), 3);
            let groove = crate::modern::groove(t, 34);
            p.round(track, 1.5, &mut |_, _, _| groove);
            let fill = Rect::new(track.x, track.y, ((track.w as f32 * v.clamp(0.0, 1.0)) as i32).max(2), 3);
            // nearly full: red, as a disk that needs room
            let a = if v > 0.9 { (248, 113, 113) } else { t.accent };
            p.round(fill, 1.5, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, 230));
        }
        // its cells, each to the right of its column
        let cell_base = if cells_up { if compact { y + 19 } else { y + pad + 26 } } else { y + (h as f32 / 2.0 + CELL * 0.42).round() as i32 };
        if tooled {
            // its tools in place of its cells, each on a soft square
            for (name, tr) in row.tools.iter().zip(tool_rects(r, l, i)) {
                p.round(tr, 6.0, &mut |_, _, _| t.lit(40));
                crate::ribbon::draw_icon(p, name, tr.x + (TOOL - 16) / 2, tr.y + (TOOL - 16) / 2, 16, t.text, false);
            }
        } else {
            for (k, c) in row.cells.iter().enumerate() {
                let cw = p.width(c, CELL, false) as i32;
                p.text(c, CELL, col_right[k] - cw, cell_base, t.dim, false);
            }
        }
        // its "…": three dots; or its button
        if !row.menu.is_empty() {
            let m = more_rect(r.x, w, y, h);
            for d in 0..3 {
                let dot = Rect::new(m.x + m.w / 2 - 8 + d * 7, m.y + m.h / 2 - 1, 3, 3);
                p.round(dot, 1.5, &mut |_, _, _| crate::rgba(t.dim.0, t.dim.1, t.dim.2, 255));
            }
        } else if !row.action.is_empty() {
            let a = action_rect(Rect::new(r.x, y, w, h), w);
            p.icon(&format!("{}-16", row.action), a.x + 4, a.y + 4, t.dim);
        }
    }
    if bar {
        // the thin bar: where the rows shown are among all of them
        let n = l.rows.len() as f32;
        let track = Rect::new(r.right() - 4, r.y + 2, 3, r.h - 4);
        let th = ((track.h as f32 * fit_n as f32 / n) as i32).max(16).min(track.h);
        let ty = track.y + ((track.h - th) as f32 * l.top as f32 / (n - fit_n as f32).max(1.0)) as i32;
        p.round(Rect::new(track.x, ty, track.w, th), 1.5, &mut |_, _, _| t.lit(90));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EditKey;

    fn rows(n: usize) -> List {
        List::new((0..n).map(|i| Row::new(format!("r{i}"), format!("โปรแกรม {i}")).more("โปรแกรมของ Windows")).collect())
    }

    #[test]
    fn keys_choose_and_keep_the_row_in_view() {
        let mut l = rows(10);
        assert!(key(&mut l, EditKey::Down, 3));
        assert_eq!(l.chosen, Some(0), "the first ↓ chooses the first row");
        for _ in 0..4 {
            key(&mut l, EditKey::Down, 3);
        }
        assert_eq!((l.chosen, l.top), (Some(4), 2), "the fifth row, scrolled so it is the last shown");
        key(&mut l, EditKey::End, 3);
        assert_eq!((l.chosen, l.top), (Some(9), 7));
        assert!(key(&mut l, EditKey::Down, 3), "at the end ↓ is still the list's");
        assert_eq!(l.chosen, Some(9));
        key(&mut l, EditKey::Home, 3);
        assert_eq!((l.chosen, l.top), (Some(0), 0));
        assert!(!key(&mut l, EditKey::Char('a'), 3), "letters are not the list's");
        assert!(!key(&mut l, EditKey::Enter, 3), "Enter is the program's");
    }

    #[test]
    fn a_click_finds_its_row_and_the_wheel_scrolls() {
        let mut l = rows(10);
        let r = Rect::new(10, 100, 300, 56 * 3 + 20);
        assert_eq!(rows_fit(r, &l), 3);
        assert_eq!(hit(r, &l, 50, 100 + 56 + 3), Some(1));
        l.scroll(2, 3);
        assert_eq!(hit(r, &l, 50, 100 + 56 + 3), Some(3), "scrolled two rows");
        l.scroll(100, 3);
        assert_eq!(l.top, 7, "never past the last");
        l.scroll(-100, 3);
        assert_eq!(l.top, 0);
        let short = List::new(vec![Row::new("a", "หนึ่ง")]);
        assert_eq!(row_height(&short), 36, "no second lines: shorter rows");
        assert_eq!(hit(r, &short, 50, 100 + 40), None, "under the last row: nothing");
    }

    /// A compact list as Windows' Installed apps (phai-os's request 10): thin rows, cells on the
    /// right in columns, the "…" found by a click, its menu's ids read back.
    #[test]
    fn a_compact_list_with_cells_and_a_menu() {
        let mut l = List::new(vec![
            Row::new("a", "ไผ่").more("Monrak Net").cells(["1.0", "6/12/2569", "12 MB"]).menu(["เปลี่ยนชื่อ", "ถอนโปรแกรม"]),
            Row::new("b", "เครื่องคิดเลข").more("Microsoft").cells(["10", "1/1/2569", "1.5 MB"]).menu(["ถอนโปรแกรม"]),
        ]);
        assert_eq!(row_height(&l), 56);
        l.compact = true;
        assert_eq!(row_height(&l), 44, "compact: thinner");
        l.roomy = true;
        assert_eq!(row_height(&l), 44, "compact wins over roomy");
        l.compact = false;
        assert_eq!(row_height(&l), 56 + 2 * ROOMY, "roomy: room above and below");
        let mut short = List::new(vec![Row::new("a", "หนึ่ง")]);
        short.roomy = true;
        assert_eq!(row_height(&short), 36 + 2 * ROOMY);
        // the two lines move down by the room added: the same place within the words' band
        #[derive(Default)]
        struct Bases(Vec<(String, i32)>);
        impl Painter for Bases {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, base: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.0.push((s.to_string(), base));
                self.width(s, size, b)
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let at = |l: &List| {
            let mut p = Bases::default();
            draw(&mut p, Rect::new(0, 0, 400, 400), l, false, "", &Theme::LIGHT);
            p.0.iter().filter(|w| w.0 == "x" || w.0 == "y" || w.0 == "1 MB").map(|w| w.1).collect::<Vec<i32>>()
        };
        let mut plain = List::new(vec![Row::new("1", "x").more("y").cells(["1 MB"]).marks(["flag"])]);
        let normal = at(&plain);
        plain.roomy = true;
        let roomy = at(&plain);
        assert_eq!(roomy.len(), 3, "{roomy:?}");
        assert_eq!(roomy, normal.iter().map(|b| b + ROOMY).collect::<Vec<_>>(), "{normal:?} then {roomy:?}");
        // the second words over three lines (Outlook's ตัวอย่างข้อความ 3 บรรทัด): wrapped, the last cut
        let long = "หนึ่ง สอง สาม สี่ ห้า หก เจ็ด แปด เก้า สิบ ".repeat(8);
        let mut three = List::new(vec![Row::new("1", "x").more(&long)]);
        let one_h = row_height(&three);
        three.more_lines = 3;
        assert_eq!(row_height(&three), one_h + 2 * MORE_LINE);
        three.more_lines = 9;
        assert_eq!(more_lines(&three), 3, "no more than three");
        let mut p = Bases::default();
        draw(&mut p, Rect::new(0, 0, 400, 400), &three, false, "", &Theme::LIGHT);
        let lines: Vec<&(String, i32)> = p.0.iter().filter(|w| long.contains(w.0.trim_end_matches('…')) && w.0 != "x").collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[1].1 - lines[0].1 == MORE_LINE && lines[2].1 - lines[1].1 == MORE_LINE, "{lines:?}");
        assert!(lines[2].0.ends_with('…'), "the last cut: {:?}", lines[2].0);
        assert!(!lines[0].0.ends_with('…') && long.starts_with(lines[0].0.as_str()));
        // very long words: only their head is wrapped, the last line still cut
        let mut huge = List::new(vec![Row::new("1", "x").more(&"ไผ่ ".repeat(200_000))]);
        huge.more_lines = 2;
        let mut p = Bases::default();
        let t0 = std::time::Instant::now();
        draw(&mut p, Rect::new(0, 0, 400, 400), &huge, false, "", &Theme::LIGHT);
        assert!(t0.elapsed().as_millis() < 500, "{:?}", t0.elapsed());
        assert!(p.0.iter().any(|w| w.0.starts_with("ไผ่") && w.0.ends_with('…')));
        // short words take one line, the others none
        let mut short3 = List::new(vec![Row::new("1", "x").more("สั้น")]);
        short3.more_lines = 3;
        let mut p = Bases::default();
        draw(&mut p, Rect::new(0, 0, 400, 400), &short3, false, "", &Theme::LIGHT);
        assert_eq!(p.0.iter().filter(|w| w.0 == "สั้น").count(), 1);
        l.roomy = false;
        l.compact = true;
        let r = Rect::new(0, 0, 500, 200);
        assert_eq!(hit_part(r, &l, 100, 10), Some(ListHit::Row(0)));
        let m = more_rect(0, 500, 44, 44);
        assert_eq!(hit_part(r, &l, m.x + 5, m.y + 5), Some(ListHit::More(1)));
        let id = menu_id("apps", "a/b", 1);
        assert_eq!(parse_menu_id(&id), Some(("apps", "a/b", 1)));
        assert_eq!(parse_menu_id("quit"), None, "a menu's own ids are not a row's");
    }

    /// Cards in a line (phai-display's Alt+Tab): read across one card high, a click finds its card,
    /// → steps along, the chosen kept in view as the line scrolls across.
    #[test]
    fn cards_in_a_line_scroll_across() {
        let mut l = List::new((0..5).map(|i| Row::new(format!("w{i}"), format!("หน้าต่าง {i}")).icon("files")).collect());
        l.view = View::Cards(220, 150);
        let cell = 220 + CARD_GAP;
        let r = Rect::new(15, 16, cell * 3, 200);
        let g = geo(r, &l);
        assert_eq!((g.cw, g.ch, g.per, g.lines, g.down), (cell, 200, 1, 3, true), "one line of three");
        assert_eq!(g.cell(0, 1), Rect::new(15 + cell, 16, cell, 200));
        assert_eq!(hit(r, &l, 15 + cell * 2 + 30, 60), Some(2));
        assert_eq!(hit(r, &l, 15 + cell * 3 + 2, 60), None, "past the last card in view");
        l.chosen = Some(4);
        keep_chosen_in_view(r, &mut l);
        assert_eq!(l.top, 2, "the fifth card the last shown");
        assert_eq!(hit(r, &l, 20, 60), Some(2));
        l.chosen = Some(0);
        keep_chosen_in_view(r, &mut l);
        assert_eq!(l.top, 0);
        assert!(move_key(r, &mut l, ListKey::Right, false));
        assert_eq!(l.chosen, Some(1), "→ the next card");
    }

    /// A row's colour icon (สารไผ่'s flag, attachment, folders: the ribbon's set) is drawn as a
    /// picture in its own colours, in rows, compact rows and other views; Phai's icons as before.
    #[test]
    fn a_row_s_colour_icon_is_drawn_in_its_colours() {
        #[derive(Default)]
        struct Seen {
            pictures: Vec<Rect>,
            icons: Vec<String>,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.width(s, size, b)
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, name: &str, _: i32, _: i32, _: (u8, u8, u8)) {
                self.icons.push(name.to_string());
            }
            fn image(&mut self, _: &[u8], _: usize, _: usize, at: Rect) {
                self.pictures.push(at);
            }
        }
        let r = Rect::new(0, 0, 400, 300);
        for (compact, more) in [(false, ""), (false, "บรรทัดสอง"), (true, "")] {
            let mut l = List::new(vec![Row::new("a", "ติดตามผล").more(more).colour_icon("flag"), Row::new("b", "โฟลเดอร์").more(more).icon("folder")]);
            l.compact = compact;
            let mut p = Seen::default();
            draw(&mut p, r, &l, false, "", &Theme::LIGHT);
            assert_eq!(p.pictures.len(), 1, "the flag as a picture ({compact}, {more:?})");
            assert!(p.pictures[0].w >= 16 && p.pictures[0].w <= 24);
            assert!(p.icons.iter().any(|i| i.starts_with("folder")) && !p.icons.iter().any(|i| i.starts_with("flag")), "{:?}", p.icons);
        }
        let mut l = List::new(vec![Row::new("a", "ติดตามผล").colour_icon("flag")]);
        l.view = View::Tiles;
        let mut p = Seen::default();
        draw(&mut p, r, &l, false, "", &Theme::LIGHT);
        assert_eq!(p.pictures.len(), 1, "in tiles too");
    }

    #[test]
    fn a_picture_keeps_its_shape() {
        assert_eq!(fit_in(32, 32, Rect::new(0, 0, 36, 36)), Rect::new(0, 0, 36, 36));
        assert_eq!(fit_in(64, 32, Rect::new(0, 0, 36, 36)), Rect::new(0, 9, 36, 18));
        assert_eq!(fit_in(0, 32, Rect::new(5, 5, 36, 36)).w, 0);
    }

    fn files(n: usize) -> List {
        List::new((0..n).map(|i| Row::new(format!("f{i}"), format!("ไฟล์ {i:03}")).icon("files").cells([format!("{i} KB")])).collect())
    }

    /// Icons in a grid (phai-files' large icons): cells along a line, a click finds its cell, the
    /// keys move along and across, the wheel scrolls a line of cells, the chosen kept in view.
    #[test]
    fn icons_in_a_grid() {
        let mut l = files(50);
        l.view = View::Icons(96);
        let r = Rect::new(0, 0, 4 + 124 * 5 + 10, 146 * 3 + 40);
        let g = geo(r, &l);
        assert_eq!((g.cw, g.ch, g.per, g.lines), (124, 146, 5, 3), "five to a line, three lines whole");
        assert_eq!(rows_fit(r, &l), 15);
        assert_eq!(hit(r, &l, 4 + 124 * 2 + 10, 146 + 10), Some(7), "line two, third cell");
        assert_eq!(hit(r, &l, 2, 10), None, "the margin is no cell");
        l.chosen = Some(7);
        assert!(move_key(r, &mut l, ListKey::Right, false));
        assert_eq!(l.chosen, Some(8));
        move_key(r, &mut l, ListKey::Down, false);
        assert_eq!(l.chosen, Some(13), "↓ goes a line: five on");
        move_key(r, &mut l, ListKey::Down, false);
        assert_eq!((l.chosen, l.top), (Some(18), 5), "the fourth line: scrolled one line");
        move_key(r, &mut l, ListKey::End, false);
        assert_eq!((l.chosen, l.top), (Some(49), 35), "the last, its line the last in view");
        move_key(r, &mut l, ListKey::Home, false);
        assert_eq!((l.chosen, l.top), (Some(0), 0));
        scroll_in(r, &mut l, 2);
        assert_eq!(l.top, 10, "two lines of five");
        scroll_in(r, &mut l, 100);
        assert_eq!(l.top, 35, "never past the last page");
        move_key(r, &mut l, ListKey::PageDown, false);
        assert_eq!(l.chosen, Some(15), "a page is the cells in view");
    }

    /// Cards in groups (phai-ui's ListView with pictures and groups: Studio's New Project): each heading
    /// on a line of its own across the list, the cards after it from a new line, two to a line; the
    /// pictures as tall as `picture_h`; ↑ ↓ go to the nearest line past a heading, a heading is never
    /// chosen; the place scrolls by lines and keeps the chosen card (and its heading) in view.
    #[test]
    fn cards_in_groups() {
        // Basic: 1 card; General: 3 cards; Web: 2 cards
        let mut rows = vec![Row::heading("Basic"), Row::new("a", "Windows program").picture(4, 2, vec![0u8; 32])];
        rows.push(Row::heading("General"));
        rows.extend((0..3).map(|i| Row::new(format!("g{i}"), format!("General {i}")).picture(4, 2, vec![0u8; 32])));
        rows.push(Row::heading("Web"));
        rows.extend((0..2).map(|i| Row::new(format!("w{i}"), format!("Web {i}")).picture(4, 2, vec![0u8; 32])));
        let mut l = List::new(rows);
        l.view = View::Icons(200);
        l.picture_h = 124;
        assert!(grouped(&l));
        let r = Rect::new(10, 20, 4 + 228 * 2 + 12, GROUP_H + 174 + GROUP_H + 174 + 40);
        let g = geo(r, &l);
        assert_eq!((g.cw, g.ch, g.per), (228, 124 + 50, 2), "two cards a line, as tall as the pictures and their words");
        let (p, total) = places(&g, &l);
        assert_eq!(p[0], Rect::new(10, 0, r.w, GROUP_H), "a heading across the list");
        assert_eq!(p[1], Rect::new(14, GROUP_H, 228, 174));
        assert_eq!(p[2].y, GROUP_H + 174, "the next heading on a line of its own, not beside the card");
        assert_eq!((p[3].x, p[4].x, p[5].x), (14, 14 + 228, 14), "General's cards two to a line");
        assert_eq!(p[5].y, p[3].y + 174);
        assert_eq!(total, 3 * GROUP_H + 4 * 174);
        // a click finds its card; on a heading, the heading (never chosen)
        assert_eq!(hit(r, &l, 14 + 228 + 20, 20 + 2 * GROUP_H + 174 + 30), Some(4));
        assert_eq!(hit(r, &l, 300, 20 + 5), Some(0));
        assert_eq!(rows_fit(r, &l), 5, "a heading, a line, a heading, a line whole");
        // ↓ from Basic's card: General's first line, the card most under it; ↓ again: its next line
        l.chosen = Some(1);
        assert!(move_key(r, &mut l, ListKey::Down, false));
        assert_eq!(l.chosen, Some(3));
        move_key(r, &mut l, ListKey::Right, false);
        assert_eq!(l.chosen, Some(4));
        move_key(r, &mut l, ListKey::Down, false);
        assert_eq!(l.chosen, Some(5), "the card under, or the nearest on the line below");
        assert_eq!(l.top, 2, "scrolled: General's heading at the top");
        move_key(r, &mut l, ListKey::Down, false);
        assert_eq!(l.chosen, Some(7), "past the Web heading");
        assert_eq!(l.top, 5, "its line in view");
        move_key(r, &mut l, ListKey::Down, false);
        assert_eq!(l.chosen, Some(7), "the last line: it stays");
        move_key(r, &mut l, ListKey::Up, false);
        move_key(r, &mut l, ListKey::Up, false);
        move_key(r, &mut l, ListKey::Up, false);
        assert_eq!(l.chosen, Some(1), "back up to Basic's card");
        assert_eq!(l.top, 0, "its heading in view over it");
        move_key(r, &mut l, ListKey::Left, false);
        assert_eq!(l.chosen, Some(1), "← at the first card: no heading to stand on");
        scroll_in(r, &mut l, 3);
        assert_eq!(l.top, 3, "three lines down (two headings and a line): General's first line of cards");
        scroll_in(r, &mut l, 100);
        assert_eq!(l.top, grouped_last_top(&p, total, r.h), "never past the last page");
        scroll_in(r, &mut l, -100);
        assert_eq!(l.top, 0);
        // drawn: the headings' words bold, each card's words under its picture
        #[derive(Default)]
        struct Seen {
            words: Vec<(String, i32, i32, bool)>,
            images: Vec<Rect>,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, y: i32, _: crate::Rgb, bold: bool) -> f32 {
                self.words.push((s.into(), x, y, bold));
                10.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
            fn image(&mut self, _: &[u8], _: usize, _: usize, r: Rect) {
                self.images.push(r);
            }
        }
        let mut seen = Seen::default();
        draw(&mut seen, r, &l, true, "", &crate::Theme::PHAI);
        let w = |s: &str| seen.words.iter().find(|x| x.0 == s).cloned();
        assert!(w("Basic").is_some_and(|x| x.3) && w("General").is_some_and(|x| x.3), "{:?}", seen.words);
        assert!(w("Web").is_none(), "the third heading is below the place");
        assert_eq!(seen.images[0], Rect::new(14 + 14, 20 + GROUP_H + 6 + 12, 200, 100), "the picture fit in 200 x 124, its shape kept");
        assert!(w("Windows program").is_some_and(|x| x.2 > 20 + GROUP_H + 6 + 124), "the words under the picture");
    }

    /// A list read down in columns (a file manager's List): ↓ goes along a column, → a column on.
    #[test]
    fn a_list_read_down() {
        let mut l = files(30);
        l.view = View::Columns;
        let r = Rect::new(0, 0, 240 * 2 + 20, 28 * 10);
        let g = geo(r, &l);
        assert_eq!((g.per, g.lines, g.down), (10, 2, true));
        assert_eq!(hit(r, &l, 240 + 10, 28 * 3 + 5), Some(13), "the second column's fourth");
        l.chosen = Some(3);
        move_key(r, &mut l, ListKey::Down, false);
        assert_eq!(l.chosen, Some(4));
        move_key(r, &mut l, ListKey::Right, false);
        assert_eq!(l.chosen, Some(14));
        move_key(r, &mut l, ListKey::Right, false);
        assert_eq!((l.chosen, l.top), (Some(24), 10), "the third column: scrolled a column across");
    }

    /// Details: a header of columns, a click on one is a sort, near its edge a widening; the
    /// rows under the header; ← → are not the list's.
    #[test]
    fn details_with_a_header() {
        let mut l = files(5);
        l.view = View::Details;
        l.columns = vec![Column::new("ชื่อ", 0), Column::new("วันที่แก้ไข", 150), Column::new("ขนาด", 90).right()];
        let r = Rect::new(0, 0, 600, 300);
        let cols = column_rects(r, &l);
        assert_eq!(cols.iter().map(|c| c.w).collect::<Vec<_>>(), vec![360, 150, 90], "the first takes the rest");
        assert_eq!(hit_part(r, &l, 400, 10), Some(ListHit::Head(1)));
        assert_eq!(hit_part(r, &l, 360, 10), Some(ListHit::Edge(0)), "the edge between the first two");
        assert_eq!(hit_part(r, &l, 100, HEAD_H + DETAIL_H + 5), Some(ListHit::Row(1)), "under the header, the second row");
        assert!(!move_key(r, &mut l, ListKey::Left, false));
        // wider together than the list: cut at its right edge, never past it (Studio's Error List in a narrow panel)
        let narrow = Rect::new(10, 0, 300, 300);
        let cols = column_rects(narrow, &l);
        assert_eq!(cols.iter().map(|c| (c.x, c.w)).collect::<Vec<_>>(), vec![(10, 120), (130, 150), (280, 30)]);
        l.columns.push(Column::new("ชนิด", 100));
        let cols = column_rects(narrow, &l);
        assert_eq!(cols[3], Rect::new(310, 0, 0, HEAD_H), "one wholly past the edge: no width");
        assert!(cols.iter().all(|c| c.right() <= narrow.right()));
    }

    /// A tree in a details view (รากไผ่'s folders, 2026-12-09): each row indented 16 a step, its
    /// ▸ or ▾ a [`ListHit::Fold`] (the row chosen too), the rest of the row a plain row; a column
    /// of class meter draws the row's share as a bar behind its cell; an indent deeper than the
    /// first column can hold stops short of the words' last room; a row without a meter, no bar.
    /// Sizes inked by their unit: GB stands out, MB plain, KB quiet; the theme's own colours.
    #[test]
    fn sizes_inked_by_their_unit() {
        let t = crate::Theme::LIGHT;
        let mb = unit_ink("1,024 MB", &t);
        assert_eq!(unit_ink("14.7 GB", &t), t.text);
        assert_eq!(unit_ink("2.1 TB", &t), t.text);
        assert!(mb != t.text && mb != t.dim, "MB between: {mb:?}");
        assert_eq!(unit_ink("365.2 KB", &t), t.dim);
        assert_eq!(unit_ink("12 B", &t), t.dim);
        assert_eq!(unit_ink("", &t), t.dim);
        assert_eq!(unit_ink("gb", &t), t.text, "one word: the unit alone");
        let (g, m, k) = (unit_hue("14.7 GB", &t), unit_hue("59 MB", &t), unit_hue("3 KB", &t));
        assert!(g != m && m != k && g != k, "three hues");
        assert_eq!(k, t.accent);
        #[derive(Default)]
        struct Inks(Vec<(String, crate::Rgb, bool)>);
        impl Painter for Inks {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, c: crate::Rgb, b: bool) -> f32 {
                self.0.push((s.to_string(), c, b));
                s.chars().count() as f32 * size * 0.5
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        let mut l = List::new(vec![Row::new("a", "a").cells(["14.7 GB", "14.7 GB"]), Row::new("b", "b").cells(["73 KB", "73 KB"])]);
        l.view = View::Details;
        l.columns = vec![Column::new("ชื่อ", 0), Column::new("ขนาด", 90).right().units(), Column::new("เดิม", 90)];
        let mut p = Inks::default();
        draw(&mut p, Rect::new(0, 0, 500, 200), &l, false, "", &t);
        let of = |w: &str| p.0.iter().filter(|x| x.0 == w).map(|x| (x.1, x.2)).collect::<Vec<_>>();
        assert_eq!(of("14.7 GB"), vec![(t.text, false), (t.dim, false)], "the units column inked, none bold, the other as before");
        assert_eq!(of("73 KB"), vec![(t.dim, false), (t.dim, false)]);
        // the words smaller with the list's font: the name and the cells, the header no larger
        struct Sizes(Vec<(String, f32)>);
        impl Painter for Sizes {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                self.0.push((s.to_string(), size));
                10.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        l.font = 12.0;
        let mut p = Sizes(Vec::new());
        draw(&mut p, Rect::new(0, 0, 500, 200), &l, false, "", &t);
        let size = |w: &str| p.0.iter().find(|x| x.0 == w).unwrap().1;
        assert_eq!((size("a"), size("73 KB"), size("ขนาด")), (12.0, 11.5, 11.0));
        l.font = 2.0;
        assert_eq!(words_size(&l), 8.0, "never too small to read");
    }

    /// A column that shares takes the room a wide window gives, the first its own width and the sizes their
    /// place at the right; in a narrow one the first gives way first; a roomy list's rows are taller, hit where drawn.
    #[test]
    fn a_column_that_shares_and_roomy_details() {
        let mut l = List::new(vec![Row::heading("ใช้"), Row::new("a", "ก"), Row::new("b", "ข")]);
        l.view = View::Details;
        l.columns = vec![Column::new("ชื่อ", 300), Column::new("ทำอะไร", 200).share(), Column::new("ขนาด", 90).right()];
        let widths = |l: &List, w: i32| column_rects(Rect::new(0, 0, w, 400), l).iter().map(|c| c.w).collect::<Vec<_>>();
        assert_eq!(widths(&l, 1600), [300, 1210, 90]);
        assert_eq!(widths(&l, 590), [300, 200, 90]);
        assert_eq!(widths(&l, 500), [210, 200, 90], "the names give way first");
        assert_eq!(widths(&l, 300), [120, 180, 0], "never past the edge");
        l.columns[1].share = false;
        assert_eq!(widths(&l, 1600), [1310, 200, 90], "as before without one");
        assert_eq!(detail_h(&l), DETAIL_H);
        l.roomy = true;
        assert_eq!(detail_h(&l), DETAIL_H + 2 * ROOMY);
        let r = Rect::new(0, 0, 600, 400);
        assert_eq!(hit_part(r, &l, 50, HEAD_H + detail_h(&l) * 2 + 3), Some(ListHit::Row(2)));
        l.click(0, false, false);
        assert_eq!(l.chosen, None, "a heading is never chosen");
    }

    #[test]
    fn a_details_view_with_no_columns_has_no_header() {
        // Windows' TreeView: its rows from the top, a click there is a row, not a heading
        let mut l = List::new(vec![Row::new("1", "งาน").fold(true), Row::new("2", "เอกสาร").depth(1)]);
        l.view = View::Details;
        let r = Rect::new(0, 0, 200, 100);
        assert_eq!(head_h(&l), 0);
        assert_eq!(geo(r, &l).cell(0, 0).y, 0);
        assert_eq!(hit_part(r, &l, 100, 5), Some(ListHit::Row(0)));
        assert_eq!(hit_part(r, &l, 100, DETAIL_H + 5), Some(ListHit::Row(1)));
        l.columns = vec![Column::new("ชื่อ", 0)];
        assert_eq!(head_h(&l), HEAD_H, "with columns: the header, as before");
        assert_eq!(hit_part(r, &l, 100, 5), Some(ListHit::Head(0)));
        l.view = View::Rows;
        assert_eq!(head_h(&l), 0);
    }

    #[test]
    fn a_tree_with_folds_and_a_meter_column() {
        #[derive(Default)]
        struct Seen {
            rounds: Vec<Rect>,
            words: Vec<(String, i32)>,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.rounds.push(r);
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                self.words.push((s.into(), x));
                10.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        let mut l = List::new(vec![
            Row::new("0", "D:").fold(true).meter(1.0).cells(["100 %"]),
            Row::new("1", "Project.Rust").depth(1).fold(false).meter(0.5).cells(["50 %"]),
            Row::new("2", "[ไฟล์ 12 ไฟล์]").depth(1).cells(["0 %"]),
            Row::new("3", "ลึกมาก").depth(400).fold(false),
        ]);
        l.view = View::Details;
        l.columns = vec![Column::new("ชื่อ", 0), Column::new("% ของโฟลเดอร์แม่", 120).meter()];
        let r = Rect::new(0, 0, 520, 300);
        let row_y = |i: i32| HEAD_H + i * DETAIL_H + DETAIL_H / 2;
        // the ▸ of the second row, one step in
        let f = fold_rect(Rect::new(0, HEAD_H + DETAIL_H, 520, DETAIL_H), 1);
        assert_eq!(f.x, 6 + 16);
        assert_eq!(hit_part(r, &l, f.x + 6, row_y(1)), Some(ListHit::Fold(1)));
        assert_eq!(hit_part(r, &l, 200, row_y(1)), Some(ListHit::Row(1)), "the rest of the row is the row");
        assert_eq!(hit_part(r, &l, 6 + 16 + 6, row_y(2)), Some(ListHit::Row(2)), "a leaf has no fold");
        let mut p = Seen::default();
        draw(&mut p, r, &l, true, "", &crate::Theme::PHAI);
        let x_of = |w: &str| p.words.iter().find(|x| x.0 == w).map(|x| x.1).unwrap();
        assert_eq!(x_of("Project.Rust") - x_of("D:"), 16, "one step deeper, 16 further in");
        assert_eq!(x_of("[ไฟล์ 12 ไฟล์]"), x_of("Project.Rust"), "a leaf at the same depth lines up");
        assert!(x_of("ลึกมาก") <= 400 - 60 + 12, "a deep row stops where the words still have room: {}", x_of("ลึกมาก"));
        // the meter column: a track and a bar per row that has a meter, the bar its share wide
        let col = column_rects(r, &l)[1];
        let bars: Vec<Rect> = p.rounds.iter().copied().filter(|b| b.x == col.x + 4).collect();
        assert_eq!(bars.len(), 4, "two rows with meters: a track and a bar each: {bars:?}");
        assert_eq!(bars[1].w, col.w - 8, "100 %: the whole track");
        assert_eq!(bars[3].w, (col.w - 8) / 2, "50 %: half");

        // tick boxes (the folders to delete): a column of their own, the tree after it
        l.rows[1].check = Some(true);
        l.rows[2].check = Some(false);
        let c1 = Rect::new(0, HEAD_H + DETAIL_H, 520, DETAIL_H);
        let first = column_rects(r, &l)[0];
        let parts = tree_parts(&l, &l.rows[1], c1, first);
        assert_eq!(parts.fold.x, 6 + 16, "the fold stays where the tree puts it");
        assert_eq!(parts.check.x, parts.fold.right() + 2 + 6, "the box right beside the fold");
        assert_eq!(hit_part(r, &l, parts.check.x + 8, row_y(1)), Some(ListHit::Check(1)));
        assert_eq!(hit_part(r, &l, parts.fold.x + 6, row_y(1)), Some(ListHit::Fold(1)));
        let root = tree_parts(&l, &l.rows[0], Rect::new(0, HEAD_H, 520, DETAIL_H), first);
        assert_eq!(hit_part(r, &l, root.check.x + 8, row_y(0)), Some(ListHit::Row(0)), "a row with no box: there is the row");
        assert_eq!(parts.left - root.left, 16, "pictures line up a step apart, box or not");
        let c1_check = parts.check;
        let mut p = Seen::default();
        draw(&mut p, r, &l, true, "", &crate::Theme::PHAI);
        let x_of = |w: &str| p.words.iter().find(|x| x.0 == w).map(|x| x.1).unwrap();
        assert_eq!(x_of("Project.Rust") - x_of("D:"), 16, "still one step deeper");
        assert_eq!(p.rounds.iter().filter(|b| *b == &c1_check).count(), 1, "the box drawn beside its fold");
        assert_eq!(p.rounds.iter().filter(|b| b.w == 16 && b.h == 16).count(), 2, "two boxes drawn");
        let washes = |p: &Seen| p.rounds.iter().filter(|b| b.x == 0 && b.w >= 500 && b.h == DETAIL_H - 2).count();
        assert_eq!(washes(&p), 1, "the ticked row washed (row 1; none chosen)");

        // the boxes in a column of their own (the owner: "ช่องติ๊ก เอาไปไว้หลัง column โฟลเดอร์")
        l.columns.insert(1, Column::new("ลบ", 50).check());
        for row in &mut l.rows {
            row.cells.insert(0, String::new());
        }
        let cols = column_rects(r, &l);
        let tick_col = cols[1];
        let parts = tree_parts(&l, &l.rows[1], c1, cols[0]);
        assert_eq!(parts.left, parts.fold.right() + 2, "no room for a box beside the fold now");
        assert_eq!(hit_part(r, &l, tick_col.x + 3, row_y(1)), Some(ListHit::Check(1)), "anywhere in its cell");
        assert_eq!(hit_part(r, &l, tick_col.x + 3, row_y(0)), Some(ListHit::Row(0)), "a row with no box");
        assert_eq!(hit_part(r, &l, parts.left + 4, row_y(1)), Some(ListHit::Row(1)), "beside the fold is the row");
        let mut p = Seen::default();
        draw(&mut p, r, &l, false, "", &crate::Theme::LIGHT);
        let boxes: Vec<Rect> = p.rounds.iter().copied().filter(|b| b.w == 16 && b.h == 16).collect();
        assert_eq!(boxes.len(), 2);
        assert!(boxes.iter().all(|b| b.x == tick_col.x + (tick_col.w - 16) / 2), "in the middle of the column: {boxes:?}");
        assert_eq!(p.words.iter().filter(|w| w.0 == "50 %").count(), 1, "the other cells move along one");
    }

    /// Many chosen: Ctrl adds and takes one, Shift a run from the anchor (and with the keys),
    /// Ctrl+A all; headings never.
    #[test]
    fn many_rows_chosen() {
        let mut l = files(10);
        l.rows.insert(0, Row::heading("ปักหมุด"));
        l.click(0, false, false);
        assert_eq!(l.chosen, None, "a heading is never chosen");
        l.click(2, false, false);
        assert_eq!(l.selected(), vec![2]);
        l.click(5, true, false);
        assert_eq!(l.selected(), vec![2, 5], "Ctrl adds");
        l.click(2, true, false);
        assert_eq!(l.selected(), vec![5], "Ctrl again takes it away");
        l.click(8, false, true);
        assert_eq!(l.selected(), vec![2, 3, 4, 5, 6, 7, 8], "Shift: a run from the anchor (the last Ctrl+click, as Explorer has it)");
        l.click(5, false, false);
        l.click(7, false, true);
        assert_eq!(l.selected(), vec![5, 6, 7], "a plain click moves the anchor");
        l.click(3, false, false);
        assert_eq!(l.selected(), vec![3], "a plain click: that one alone");
        let r = Rect::new(0, 0, 300, 36 * 20);
        move_key(r, &mut l, ListKey::Down, true);
        move_key(r, &mut l, ListKey::Down, true);
        assert_eq!(l.selected(), vec![3, 4, 5], "Shift with ↓");
        move_key(r, &mut l, ListKey::Home, false);
        assert_eq!(l.selected(), vec![1], "Home steps over the heading");
        move_key(r, &mut l, ListKey::Up, false);
        assert_eq!(l.selected(), vec![1], "↑ at the top stays: a heading is no row to stand on");
        move_key(r, &mut l, ListKey::All, false);
        assert_eq!(l.selected().len(), 10, "Ctrl+A: every row but the heading");
    }

    /// A band dragged over a grid chooses what it touches; with Ctrl what was chosen stays.
    #[test]
    fn a_band_chooses_what_it_touches() {
        let mut l = files(20);
        l.view = View::Icons(48);
        let r = Rect::new(0, 0, 4 + 96 * 4 + 10, 400);
        // over the first two cells of the first two lines
        band(r, &mut l, (10, 10), (4 + 96 + 40, 98 + 40), &BTreeSet::new());
        assert_eq!(l.selected(), vec![0, 1, 4, 5]);
        assert!(l.band.is_some());
        let keep: BTreeSet<usize> = [10].into();
        band(r, &mut l, (10, 10), (20, 20), &keep);
        assert_eq!(l.selected(), vec![0, 10], "Ctrl: the one before stays");
    }

    /// Typing finds the next row its words begin: again the same letter goes on to the next.
    #[test]
    fn typing_finds_a_row() {
        let l = List::new(vec![Row::new("a", "เอกสาร"), Row::new("b", "Downloads"), Row::new("c", "ดนตรี"), Row::new("d", "desktop")]);
        assert_eq!(find(&l, "d"), Some(1), "letters of any case");
        let mut l2 = l.clone();
        l2.chosen = Some(1);
        assert_eq!(find(&l2, "d"), Some(3), "the next with it");
        assert_eq!(find(&l2, "do"), Some(1), "more letters stay on the one chosen");
        assert_eq!(find(&l, "ด"), Some(2), "Thai");
        assert_eq!(find(&l, "x"), None);
    }

    /// New rows (a folder read again) keep the choice on the same ids.
    #[test]
    fn new_rows_keep_the_choice() {
        let mut l = files(5);
        l.click(1, false, false);
        l.click(3, true, false);
        let mut again = files(6);
        again.rows.swap(1, 4);
        l.set_rows(again.rows);
        assert_eq!(l.selected(), vec![3, 4], "f3 stays fourth, f1 is now fifth");
    }

    /// The side of a file manager: headings, a meter, a button at a row's end.
    #[test]
    fn a_side_with_headings_meters_and_a_button() {
        let mut l = List::new(vec![Row::heading("เครื่องนี้"), Row::new("disk", "ดิสก์ระบบ").icon("disk").meter(0.18), Row::new("usb", "PHAITEST").icon("usb").meter(0.42).action("eject")]);
        l.compact = true;
        let r = Rect::new(0, 0, 200, 32 * 3);
        assert_eq!(hit_part(r, &l, 50, 32 + 10), Some(ListHit::Row(1)));
        let a = action_rect(Rect::new(0, 64, 200, 32), 200);
        assert_eq!(hit_part(r, &l, a.x + 4, a.y + 4), Some(ListHit::Action(2)));
        assert_eq!(l.rows[1].meter, Some(0.18));
    }

    /// A program's row is drawn with the program's own picture, never with a line icon of its name that may not be there
    /// (Phai's list of programs had empty places, 2026-12-29); any other row's icon stays Phai's line icon.
    #[test]
    fn a_programs_own_picture_in_a_row() {
        #[derive(Default)]
        struct Seen {
            own: Vec<(String, Rect)>,
            line: Vec<String>,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                10.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, name: &str, _: i32, _: i32, _: crate::Rgb) {
                self.line.push(name.into());
            }
            fn app_icon(&mut self, name: &str, r: Rect, _: crate::Rgb) {
                self.own.push((name.into(), r));
            }
        }
        let rows = |two: bool| {
            let more = if two { "รุ่น 1.5.4" } else { "" };
            List::new(vec![Row::new("photos", "ดูรูปไผ่").more(more).program_icon("photos"), Row::new("lan", "เครือข่าย").more(more).icon("network")])
        };
        for (two, side) in [(true, 32), (false, 20)] {
            let mut p = Seen::default();
            draw(&mut p, Rect::new(0, 0, 400, 300), &rows(two), false, "", &Theme::PHAI);
            assert_eq!(p.own.len(), 1, "one a program: {:?}", p.own);
            assert_eq!((p.own[0].0.as_str(), p.own[0].1.w, p.own[0].1.h), ("photos", side, side));
            assert_eq!(p.line.len(), 1, "the other a line icon: {:?}", p.line);
            assert!(p.line[0].starts_with("network"));
        }
        let mut p = Seen::default();
        assert!(draw_picture_only(&mut p, &rows(true).rows[0], Rect::new(0, 0, 48, 48), false, &Theme::PHAI));
        assert_eq!((p.own.len(), p.line.len()), (1, 0));
    }

    /// Icons on a desktop (class `desktop`): a colour icon a cell, no band behind the one chosen, the
    /// one whose spring is up larger, higher and glowing, its words with a shadow under them; in a
    /// column one cell wide; a hundred thousand draw only what is in view.
    #[test]
    fn icons_on_a_desktop() {
        #[derive(Default)]
        struct Seen {
            icons: Vec<(String, Rect, bool)>,
            rounds: usize,
            words: Vec<(String, i32, i32)>,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.rounds += 1;
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, y: i32, _: crate::Rgb, _: bool) -> f32 {
                self.words.push((s.into(), x, y));
                10.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
            fn app_icon_lit(&mut self, name: &str, r: Rect, _: crate::Rgb, lit: bool) {
                self.icons.push((name.into(), r, lit));
            }
        }
        let mut l = List::new(vec![Row::new("about", "ไผ่มีอะไรให้").icon("mark"), Row::new("files", "ไฟล์").icon("files"), Row::new("set", "ตั้งค่า").icon("settings")]);
        l.view = View::Icons(28);
        l.chosen = Some(0);
        let r = Rect::new(8, 46, 104, 600);
        let mut p = Seen::default();
        draw_desktop(&mut p, r, &l, &|i| if i == 1 { 1.0 } else { 0.0 }, &Theme::PHAI);
        assert_eq!(p.rounds, 0, "no band, no frame");
        assert_eq!(p.icons.len(), 3);
        let (a, b) = (p.icons[0].1, p.icons[1].1);
        let c0 = geo(r, &l).cell(0, 0);
        assert_eq!((a.w, a.x + a.w / 2), (28, c0.x + c0.w / 2), "in the middle of its cell");
        assert!(b.w == 38 && p.icons[1].2 && !p.icons[0].2, "swollen and glowing: {:?}", p.icons[1]);
        assert!(b.y < geo(r, &l).cell(0, 1).y + 8, "raised");
        assert_eq!(p.words.len(), 6, "each name and its shadow");
        // a name longer than its cell goes on to a second line, not cut
        let mut long = List::new(vec![Row::new("win", "แอป Windows ของเครื่องนี้").icon("window")]);
        long.view = View::Icons(28);
        let mut q = Seen::default();
        draw_desktop(&mut q, Rect::new(0, 0, 104, 200), &long, &|_| 0.0, &Theme::PHAI);
        assert_eq!(q.words.len(), 4, "two lines, each with its shadow: {:?}", q.words);
        assert!(q.words[2].2 > q.words[0].2);
        assert_eq!((p.words[0].1 - 1, p.words[0].2 - 1), (p.words[1].1, p.words[1].2), "the shadow 1 down and right");
        assert!(geo(r, &l).per == 1, "one column");
        assert_eq!(hit(r, &l, r.x + 40, r.y + 20), Some(0));
        // a spring past its end or not a number: no wilder than its swell
        let mut p = Seen::default();
        draw_desktop(&mut p, r, &l, &|_| f32::NAN, &Theme::PHAI);
        assert!(p.icons.iter().all(|i| i.1.w == 28 && !i.2));
        let mut big = files(100_000);
        big.view = View::Icons(28);
        let mut p = Seen::default();
        draw_desktop(&mut p, Rect::new(0, 0, 800, 600), &big, &|_| 0.0, &Theme::PHAI);
        assert!(p.icons.len() < 200, "{}", p.icons.len());
    }

    /// Only the rows in view are drawn: a hundred thousand files draw no slower than a page.
    #[test]
    fn a_huge_folder_draws_only_what_is_in_view() {
        struct Count(usize);
        impl Painter for Count {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                self.0 += 1;
                10.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        for view in [View::Rows, View::Details, View::Icons(96), View::Small, View::Columns, View::Tiles] {
            let mut l = files(100_000);
            l.view = view;
            l.columns = vec![Column::new("ชื่อ", 0), Column::new("ขนาด", 90)];
            l.top = 50_000;
            let mut p = Count(0);
            let t = std::time::Instant::now();
            draw(&mut p, Rect::new(0, 0, 800, 600), &l, true, "", &Theme::PHAI);
            assert!(p.0 > 0 && p.0 < 400, "{view:?}: {} words drawn", p.0);
            assert!(t.elapsed().as_millis() < 300, "{view:?}: {:?}", t.elapsed());
        }
    }

    /// People to choose from (phai-display's login page): one line in the middle of the place,
    /// each a round picture with the name under it, the one chosen on a ringed card with its name
    /// bold; a click and the arrows find them where they are drawn; more than fit go below.
    #[test]
    fn people_in_a_line_in_the_middle() {
        #[derive(Default)]
        struct Seen {
            rounds: Vec<Rect>,
            icons: Vec<(String, i32, i32)>,
            words: Vec<(String, i32, bool)>,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.rounds.push(r);
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: crate::Rgb, bold: bool) -> f32 {
                self.words.push((s.into(), x, bold));
                10.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, name: &str, x: i32, y: i32, _: crate::Rgb) {
                self.icons.push((name.into(), x, y));
            }
        }
        let mut l = List::new(vec![Row::new("somchai", "สมชาย"), Row::new("malee", "มาลี"), Row::new("", "คนอื่นในออฟฟิศ").icon("users")]);
        l.view = View::People;
        l.chosen = Some(1);
        let r = Rect::new(0, 400, 1280, 104);
        let g = geo(r, &l);
        let x0 = (1280 - (3 * PERSON_W + 2 * PERSON_GAP)) / 2;
        assert_eq!((g.cell(0, 0).x, g.cell(0, 1).x, g.cell(0, 2).x), (x0, x0 + 124, x0 + 248), "in the middle");
        assert_eq!(hit(r, &l, x0 + 124 + 50, 450), Some(1));
        assert_eq!(hit(r, &l, 20, 450), None, "beside them, no one");
        let mut p = Seen::default();
        draw(&mut p, r, &l, false, "", &crate::Theme::PHAI);
        assert_eq!(p.rounds.len(), 10, "three pictures, each its shadow, drop and name's pill, and the chosen one's ring: {:?}", p.rounds);
        let drop = Rect::new(x0 + 124 + (PERSON_W - 60) / 2, 406, 60, 60);
        assert_eq!(p.rounds[4], drop.grow(6), "the chosen one's ring around its drop, no box");
        assert!(p.rounds.iter().all(|q| q.x >= x0 - 4 && q.bottom() <= 400 + PERSON_H), "within their cards: {:?}", p.rounds);
        assert_eq!(p.icons.iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), ["user", "user", "users"], "the row's icon, else a person");
        assert!(p.words.iter().any(|w| w.0 == "มาลี" && w.2) && p.words.iter().any(|w| w.0 == "สมชาย" && !w.2), "the chosen name bold: {:?}", p.words);
        // the arrows go along the line
        assert!(move_key(r, &mut l, ListKey::Right, false));
        assert_eq!(l.chosen, Some(2));
        // a narrow screen: as many as fit in the line, its middle kept
        let narrow = Rect::new(0, 400, 250, 300);
        let g = geo(narrow, &l);
        assert_eq!(g.per, 2);
        assert_eq!(g.cell(0, 0).x, (250 - 236) / 2);
        assert_eq!(g.cell(0, 2).y, 400 + PERSON_H, "the third below");
        // none: nothing drawn, no panic
        let none = List { view: View::People, ..List::default() };
        assert_eq!(hit(r, &none, 640, 450), None);
    }
    /// Words found lit behind them, where they stand: in the words and in the second line; one past
    /// the cut, one off a letter's edge, an empty or reversed one: none drawn, no fault.
    #[test]
    fn words_found_are_lit_where_they_stand() {
        #[derive(Default)]
        struct Lit(Vec<Rect>, Vec<(String, i32)>);
        impl Painter for Lit {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push(r);
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                self.1.push((s.to_string(), x));
                s.chars().count() as f32 * 10.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 10.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        let who = "สมชาย ใจดี";
        let at = who.find("ใจ").unwrap();
        let more = "ประชุม พรุ่งนี้";
        let m = more.find("พรุ่ง").unwrap();
        let row = Row::new("a", who).more(more).hits(vec![(at, at + "ใจ".len()), (1, 2), (5, 5), (9, 3), (999, 1000)]).more_hits(vec![(m, m + "พรุ่ง".len())]);
        let l = List::new(vec![row]);
        let mut p = Lit::default();
        draw(&mut p, Rect::new(0, 0, 600, 200), &l, false, "", &Theme::LIGHT);
        let x = p.1.iter().find(|(s, _)| s == who).unwrap().1;
        let mx = p.1.iter().find(|(s, _)| s == more).unwrap().1;
        let lit: Vec<(i32, i32)> = p.0.iter().map(|r| (r.x, r.w)).collect();
        assert_eq!(lit, vec![(x + 60 - 1, 20 + 2), (mx + 70 - 1, 50 + 2)], "{lit:?}");
        // cut to fit: a hit past the cut is not drawn
        let row = Row::new("b", "ก".repeat(200)).more("x").hits(vec![(3 * 190, 3 * 195)]);
        let mut p = Lit::default();
        draw(&mut p, Rect::new(0, 0, 300, 200), &List::new(vec![row]), false, "", &Theme::LIGHT);
        assert!(p.0.is_empty(), "{:?}", p.0);
    }

    /// A heading that folds in a rows view (a mail list's group by date): its ▾ or ▸ drawn before its
    /// words, which move over; a press anywhere on it is a Fold, never a choice; a heading that does
    /// not fold stays as it was.
    #[test]
    fn a_heading_folds_its_group_in_a_rows_view() {
        #[derive(Default)]
        struct Seen(Vec<Rect>, Vec<(String, i32)>);
        impl Painter for Seen {
            fn fill(&mut self, r: Rect, _: u32) {
                self.0.push(r);
            }
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                self.1.push((s.to_string(), x));
                s.chars().count() as f32 * 10.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 10.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        let r = Rect::new(0, 0, 400, 300);
        let rows = vec![Row::heading("วันนี้").fold(true), Row::new("a", "สมชาย"), Row::heading("เมื่อวาน").fold(false), Row::heading("เก่ากว่า")];
        let mut l = List::new(rows);
        let mut p = Seen::default();
        draw(&mut p, r, &l, false, "", &Theme::LIGHT);
        let x_of = |p: &Seen, w: &str| p.1.iter().find(|(s, _)| s == w).unwrap().1;
        assert_eq!(x_of(&p, "วันนี้"), r.x + 24, "after its ▾");
        assert_eq!(x_of(&p, "เก่ากว่า"), r.x + 8, "a heading that does not fold: as before");
        let h = row_height(&l);
        let open = heading_fold_rect(r.x, r.y, h);
        let shut = heading_fold_rect(r.x, r.y + 2 * h, h);
        assert!(p.0.iter().any(|f| open.contains(f.x, f.y)) && p.0.iter().any(|f| shut.contains(f.x, f.y)), "each drawn in its place");
        assert_eq!(hit_part(r, &l, 300, h / 2), Some(ListHit::Fold(0)), "anywhere on the heading");
        assert_eq!(hit_part(r, &l, 20, 2 * h + h / 2), Some(ListHit::Fold(2)));
        assert_eq!(hit_part(r, &l, 20, 3 * h + h / 2), Some(ListHit::Row(3)), "a heading that does not fold");
        l.click(0, false, false);
        assert_eq!(l.chosen, None, "a heading is never chosen");
    }

    /// A strong row (Outlook's unread mail): its words bold, its second line in the accent colour, an
    /// accent bar at its left; a row that is not strong as before; its hits measured in bold.
    #[test]
    fn a_strong_row_is_bold_with_a_bar() {
        #[derive(Default)]
        struct Seen(Vec<Rect>, Vec<(String, bool, crate::Rgb)>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push(r);
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, c: crate::Rgb, bold: bool) -> f32 {
                self.1.push((s.to_string(), bold, c));
                s.chars().count() as f32 * 10.0
            }
            fn width(&mut self, s: &str, _: f32, bold: bool) -> f32 {
                s.chars().count() as f32 * if bold { 12.0 } else { 10.0 }
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        let t = &Theme::LIGHT;
        let r = Rect::new(0, 0, 500, 200);
        let rows = vec![Row::new("a", "สมชาย").more("ประชุม").strong(true).hits(vec![(0, "สม".len())]), Row::new("b", "สมศรี").more("งบ")];
        let mut p = Seen::default();
        draw(&mut p, r, &List::new(rows), false, "", t);
        let of = |w: &str| p.1.iter().find(|(s, _, _)| s == w).cloned().unwrap();
        assert!(of("สมชาย").1 && !of("สมศรี").1, "bold only when strong");
        assert_eq!(of("ประชุม").2, t.accent);
        assert_eq!(of("งบ").2, t.dim);
        let h = row_height(&List::new(vec![Row::new("x", "x").more("y")]));
        let bars: Vec<&Rect> = p.0.iter().filter(|b| b.w == 3 && b.x == r.x + 1).collect();
        assert_eq!(bars.len(), 1, "one bar, the strong row's");
        assert!(bars[0].y < h, "in the first row");
        // the hit is as wide as its bold letters
        assert!(p.0.iter().any(|b| b.w == 2 * 12 + 2), "{:?}", p.0);
    }

    /// A row's marks (Outlook's attachment, flag, importance): drawn at its right, under the cells on a
    /// two-line row and before them on a one-line one, never more than MOST_MARKS; the words they sit
    /// beside are cut shorter to make room.
    #[test]
    fn a_row_shows_a_face_where_its_icon_goes() {
        #[derive(Default)]
        struct Seen {
            words: Vec<(String, i32, (u8, u8, u8))>,
            discs: Vec<(Rect, u32)>,
            icons: usize,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, f: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.discs.push((r, f(0, 0, -5.0)));
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, x: i32, _: i32, c: (u8, u8, u8), b: bool) -> f32 {
                self.words.push((s.to_string(), x, c));
                self.width(s, size, b)
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {
                self.icons += 1;
            }
        }
        let l = List::new(vec![
            Row::new("1", "สมชาย ใจดี").more("ประชุม").face("สมชาย ใจดี").colour_icon("mark-read"),
            Row::new("2", "wichai").more("x").face(" wichai "),
            Row::new("3", "เวลา").more("x").face("เวลา"),
            Row::new("4", "\"(ไม่มีผู้รับ)\"").more("x").face("\"(ไม่มีผู้รับ)\""),
            Row::new("5", "...").more("x").face("..."),
        ]);
        let mut p = Seen::default();
        draw(&mut p, Rect::new(0, 0, 400, 600), &l, false, "", &Theme::LIGHT);
        let letters: Vec<&str> = p.words.iter().filter(|w| w.2 == (255, 255, 255)).map(|w| w.0.as_str()).collect();
        assert_eq!(letters, ["ส", "W", "ว", "ม", "?"], "first letters alone, past quotes, brackets and a leading vowel");
        assert_eq!((face_letter("ฝ่ายบุคคล"), face_letter("ร้านไผ่งาม"), face_letter("  "), face_letter("123 ทีม")), ("ฝ".into(), "ร".into(), "?".to_string(), "1".to_string()));
        // the disc in each row's square, its colour the name's; the words after it
        let h = row_height(&l);
        let discs: Vec<&(Rect, u32)> = p.discs.iter().filter(|d| d.0.w == 36 && d.0.h == 36).collect();
        assert_eq!(discs.len(), 5, "{:?}", p.discs);
        let c = face_colour("สมชาย ใจดี");
        assert_eq!(discs[0].1, crate::rgba(c.0, c.1, c.2, 255));
        assert_eq!(face_colour("Wichai"), face_colour(" wichai "), "case and spaces do not count");
        assert!(discs[1].0.y >= h && discs[1].0.y < 2 * h);
        let name_x = p.words.iter().find(|w| w.0 == "สมชาย ใจดี").unwrap().1;
        assert!(name_x >= discs[0].0.right(), "the words after the face");
        // a face is drawn in place of the icon; a picture is drawn in place of the face
        let mut p = Seen::default();
        let pic = crate::Picture { w: 1, h: 1, rgba: vec![0u8; 4].into() };
        let l2 = List::new(vec![Row { picture: Some(pic), ..Row::new("1", "x").face("x") }]);
        draw(&mut p, Rect::new(0, 0, 400, 100), &l2, false, "", &Theme::LIGHT);
        assert!(!p.words.iter().any(|w| w.2 == (255, 255, 255)), "the picture, not the face");
        // the names spread over the colours
        let names = ["สมชาย", "วิภาวดี", "ฝ่ายบุคคล", "ร้านไผ่งาม", "ประเสริฐ", "กนกวรรณ", "ทีมงานไผ่", "somchai@example.com"];
        let colours: std::collections::BTreeSet<(u8, u8, u8)> = names.iter().map(|n| face_colour(n)).collect();
        assert!(colours.len() >= 4, "{colours:?}");
    }

    #[test]
    fn marks_sit_at_the_row_s_right_and_the_words_make_room() {
        #[derive(Default)]
        struct Seen(Vec<String>, Vec<(String, i32)>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                self.1.push((s.to_string(), x));
                s.chars().count() as f32 * 10.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 10.0
            }
            fn icon(&mut self, name: &str, _: i32, _: i32, _: crate::Rgb) {
                self.0.push(name.to_string());
            }
        }
        let r = Rect::new(0, 0, 400, 200);
        let long = "ก".repeat(60);
        let draw_one = |row: Row| {
            let mut p = Seen::default();
            draw(&mut p, r, &List::new(vec![row]), false, "", &Theme::LIGHT);
            p
        };
        let plain = draw_one(Row::new("a", "สมชาย").more(long.as_str()).cells(["10:20"]));
        let marked = draw_one(Row::new("a", "สมชาย").more(long.as_str()).cells(["10:20"]).marks(["attach", "flag", "high-importance", "low-importance", "reply", "mark-read"]));
        let cut = |p: &Seen| p.1.iter().find(|(s, _)| s.starts_with('ก')).map(|(s, _)| s.chars().count()).unwrap();
        assert!(cut(&marked) < cut(&plain), "the second line makes room: {} < {}", cut(&marked), cut(&plain));
        assert_eq!(MOST_MARKS, 4);
        // one-line rows: the words make room
        let one = |marks: &[&str]| {
            let mut l = List::new(vec![Row::new("a", long.as_str()).cells(["10:20"]).marks(marks.iter().copied())]);
            l.compact = true;
            let mut p = Seen::default();
            draw(&mut p, r, &l, false, "", &Theme::LIGHT);
            cut(&p)
        };
        assert!(one(&["attach"]) < one(&[]));
    }

    /// A row's tags (a mail's categories): pills of their colours left of the marks, the words making room;
    /// at most half the line, the rest one `+N`; dark words on yellow, white on the others.
    #[test]
    fn a_row_s_tags_are_pills_left_of_its_marks() {
        #[derive(Default)]
        struct Seen(Vec<(Rect, u32)>, Vec<(String, i32, crate::Rgb)>, Vec<i32>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, f: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push((r, f(r.x, r.y, 1.0)));
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, c: crate::Rgb, _: bool) -> f32 {
                self.1.push((s.to_string(), x, c));
                s.chars().count() as f32 * 10.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 10.0
            }
            fn icon(&mut self, _: &str, x: i32, _: i32, _: crate::Rgb) {
                self.2.push(x);
            }
        }
        let r = Rect::new(0, 0, 400, 200);
        let long = "ก".repeat(60);
        let draw_one = |row: Row| {
            let mut p = Seen::default();
            draw(&mut p, r, &List::new(vec![row]), false, "", &Theme::LIGHT);
            p
        };
        let cut = |p: &Seen| p.1.iter().find(|(s, _, _)| s.starts_with('ก')).map(|(s, _, _)| s.chars().count()).unwrap();
        let plain = draw_one(Row::new("a", "สมชาย").more(long.as_str()).cells(["10:20"]).marks(["flag"]));
        let tagged = draw_one(Row::new("a", "สมชาย").more(long.as_str()).cells(["10:20"]).marks(["flag"]).tags([("งาน", "red"), ("ด่วน", "yellow")]));
        assert!(cut(&tagged) < cut(&plain), "the second line makes room: {} < {}", cut(&tagged), cut(&plain));
        let pill = |p: &Seen, w: &str| p.1.iter().find(|(s, _, _)| s == w).cloned().unwrap_or_else(|| panic!("{w} drawn"));
        let (_, gx, white) = pill(&tagged, "งาน");
        let (_, yx, dark) = pill(&tagged, "ด่วน");
        assert!(gx < yx, "in order");
        assert_eq!(white, (255, 255, 255));
        assert_ne!(dark, (255, 255, 255), "dark words on yellow");
        // the pills sit left of the more line's end; their colours are the tiles'
        let red = crate::modern::tile_colour("tile-red");
        assert!(tagged.0.iter().any(|(_, c)| *c == crate::rgba(red.0, red.1, red.2, 255)), "a red pill");
        // many: what does not fit in half the line is one "+N"
        let many: Vec<(String, String)> = (0..12).map(|k| (format!("หมวด{k}"), "blue".to_string())).collect();
        let crowded = draw_one(Row::new("a", "สมชาย").more(long.as_str()).cells(["10:20"]).tags(many));
        let shown = crowded.1.iter().filter(|(s, _, _)| s.starts_with("หมวด")).count();
        assert!((1..12).contains(&shown), "{shown}");
        assert!(crowded.1.iter().any(|(s, _, _)| *s == format!("+{}", 12 - shown)), "+N for the rest");
        // a one-line row: the words make room
        let one = |tags: Vec<(String, String)>| {
            let mut l = List::new(vec![Row::new("a", long.as_str()).cells(["10:20"]).tags(tags)]);
            l.compact = true;
            let mut p = Seen::default();
            draw(&mut p, r, &l, false, "", &Theme::LIGHT);
            cut(&p)
        };
        assert!(one(vec![("งาน".into(), "red".into())]) < one(Vec::new()));
        // a colour not known is the tiles' default, never a panic
        let odd = draw_one(Row::new("a", "x").tags([("?", "no-such")]));
        assert!(odd.1.iter().any(|(s, _, _)| s == "?"));
    }

    /// A font list (ฟอนต์ of Phai Desktop): a row with [`Row::font`] has its words measured and
    /// drawn in that face, one without in the painter's own; a strong row stays the painter's bold.
    #[test]
    fn a_row_is_drawn_in_its_own_face() {
        #[derive(Default)]
        struct Seen {
            plain: Vec<String>,
            faced: Vec<(String, String)>,
        }
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.plain.push(s.to_string());
                self.width(s, size, b)
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn text_face(&mut self, face: &str, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.faced.push((face.to_string(), s.to_string()));
                self.width_face(face, s, size, b)
            }
            fn width_face(&mut self, _: &str, s: &str, size: f32, _: bool) -> f32 {
                // a wide face: twice the painter's own
                s.chars().count() as f32 * size
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let long = "Sarabun ".repeat(12);
        let l = List::new(vec![Row::new("1", "Sarabun").font("Sarabun"), Row::new("2", "ไม่มีหน้าตัวอักษร"), Row::new("3", long.trim()).font("Sarabun"), Row::new("4", "หนา").font("Sarabun").strong(true)]);
        let mut p = Seen::default();
        draw(&mut p, Rect::new(0, 0, 300, 400), &l, false, "", &Theme::LIGHT);
        assert!(p.faced.iter().any(|(f, s)| f == "Sarabun" && s == "Sarabun"), "{:?}", p.faced);
        assert!(p.plain.iter().any(|s| s == "ไม่มีหน้าตัวอักษร"), "a row without a face in the painter's own");
        // the long one cut by its own face's widths (wider than the painter's): shorter than the painter's cut would be
        let cut = p.faced.iter().find(|(_, s)| s.starts_with("Sarabun Sarabun")).map(|(_, s)| s.clone()).unwrap();
        assert!(cut.ends_with('…'), "{cut}");
        let mut q = Seen::default();
        let plain_cut = crate::fit(&mut q, long.trim(), 14.0, false, 200.0);
        assert!(cut.chars().count() < plain_cut.chars().count() || plain_cut.chars().count() < 10, "{cut} / {plain_cut}");
        assert!(p.plain.iter().any(|s| s == "หนา") && !p.faced.iter().any(|(_, s)| s == "หนา"), "a strong row in the painter's bold");
    }
}
