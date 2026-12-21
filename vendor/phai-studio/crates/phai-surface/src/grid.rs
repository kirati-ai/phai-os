//! A spreadsheet's grid (a panel of class `sheet` in a Phai form), as a spreadsheet program shows
//! its sheet: column letters A to XFD across the top, row numbers 1 to 1,048,576 down the left,
//! gridlines, the cells' words (numbers at the right, words at the left running over the empty
//! cells beside them, Thai shaped by the painter), the cells chosen lit with the active one ringed,
//! a box to type in over the active cell, scroll bars, and the columns' and rows' edges dragged to
//! size them. Phai Office's ปล้องไผ่ asked for it (phai-office docs/spec-plong.md, `SheetGrid`);
//! Phai Database Studio can show a million rows of results in it the same way.
//!
//! Only what is seen is drawn and asked for: the program never gives a whole sheet, it answers
//! [`Cells::shown`] for the cells in view (a sheet of 1,048,576 x 16,384 asks for some 40 x 40).
//! The cells' words are drawn by the program's own drawing ([`draw_cells`] from its `paint`, with
//! its [`Cells`]), between the form's layer ([`draw`]: paper, gridlines, headings, scroll bars)
//! and what lies over both ([`draw_over`]: the cells chosen, the active cell's ring, the box being
//! typed in). Keys are the program's to give ([`Grid::key`], [`crate::Form::grid_key`]); the
//! pointer goes through [`crate::Form::press_grid`], [`crate::Form::drag_grid`],
//! [`crate::Form::release_grid`] and the wheel through [`crate::Form::scroll`].
//!
//! Each cell's look is the program's to say ([`Shown`]): its font face, size, bold, italic,
//! underline and strike, its colour and fill, its borders ([`Lines`]), where its words sit across
//! and up and down ([`Align`], [`VAlign`], indent) and whether they wrap. Merged cells
//! ([`Grid::merges`]) are drawn, chosen and moved over as one; frozen rows and columns
//! ([`Grid::frozen`]) stay at the top and left while the rest scrolls.
//!
//! What if: the last row and column are reached and kept (never past 1,048,576 or XFD); a column
//! as wide as the window or wider shows its start and scrolls by whole columns; hidden columns
//! and rows (size 0) are passed, at most [`SCAN`] of them in one look; a drag past the grid's edge
//! scrolls it a row or column at a time; Thai typed in a cell keeps its marks with their letters
//! (the caret stops at whole letters); a number too wide for its column shows `#` as a spreadsheet
//! does, never a part of the number; a merged range larger than the view (a whole column) is drawn
//! from its rows' and columns' sizes, never by looking at each of them; a merge that crosses
//! another is grown to hold both, a bounded number of times; frozen rows or columns wider than the
//! view leave no room to scroll and nothing breaks; wrapped words never run over their cell.
//!
//! A spreadsheet's AutoFilter ([`Grid::filter`]) puts a button in each cell of its header row (a
//! press gives [`Did::FilterButton`] for the program's list of values; a sheet's tables have their
//! own, [`Grid::filters`]); cells copied are framed by marching dashes ([`Grid::copied`]); the small square at the
//! choice's corner is the fill handle (dragged, it shows the cells it reaches and leaves
//! [`Grid::filled`] for the program to fill); the sheet zooms ([`Grid::zoom`], 10 to 400 per cent:
//! sizes, words and headings drawn bigger or smaller, the program's sizes kept as they are).
//! What if: a filter over thousands of columns draws only the buttons in view; a fill dragged past
//! the edge scrolls as a choice does and never past the sheet; zooming keeps hidden rows hidden and
//! the active cell in view.

use std::collections::{BTreeMap, BTreeSet};

use crate::{desktop, edit, rgba, Control, Edit, EditKey, Form, Kind, Live, Painter, Rect, Rgb, Theme};

mod marks;
pub use marks::{icon_rect, icon_room, Bar, Icon, IconShape, Tip, ICON};

/// Rows in a sheet (as a spreadsheet's file can hold them: ECMA-376 18.3.1.73).
pub const ROWS: u32 = 1_048_576;
/// Columns in a sheet: `A` to `XFD`.
pub const COLS: u32 = 16_384;
/// The most hidden (size 0) columns or rows passed in one look across the view.
pub const SCAN: u32 = 65_536;
/// A column's width and a row's height when the program gives none (a spreadsheet's 8.43
/// letters and 15 points, at 96 to the inch).
pub const COL_W: i32 = 64;
pub const ROW_H: i32 = 20;
/// The widest column and the tallest row (a spreadsheet's 255 letters and 409 points).
pub const MAX_W: i32 = 1_790;
pub const MAX_H: i32 = 546;
/// The scroll bars' thickness.
pub const BAR: i32 = 12;

/// A cell's place, rows and columns from 0 (`A1` is 0, 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct At {
    pub row: u32,
    pub col: u32,
}

impl At {
    pub const fn new(row: u32, col: u32) -> At {
        At { row, col }
    }
}

/// A column's letters: 0 is `A`, 25 `Z`, 26 `AA`, 16,383 `XFD`.
pub fn col_name(col: u32) -> String {
    let mut n = u64::from(col) + 1;
    let mut out = Vec::with_capacity(4);
    while n > 0 {
        n -= 1;
        out.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// A cell's name: `B3`.
pub fn name(at: At) -> String {
    format!("{}{}", col_name(at.col), u64::from(at.row) + 1)
}

/// A cell from its name as a person types it in the name box: `b3`, `$B$3`, ` XFD1048576 `; None
/// for anything that is not a cell of a sheet.
pub fn parse_name(s: &str) -> Option<At> {
    let s = s.trim();
    let s = s.strip_prefix('$').unwrap_or(s);
    let split = s.find(|c: char| !c.is_ascii_alphabetic())?;
    let (letters, rest) = s.split_at(split);
    let digits = rest.strip_prefix('$').unwrap_or(rest);
    if letters.is_empty() || letters.len() > 3 || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.starts_with('0') || digits.len() > 7 {
        return None;
    }
    let mut col: u32 = 0;
    for b in letters.bytes() {
        col = col * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1;
    }
    let row: u32 = digits.parse().ok()?;
    ((1..=COLS).contains(&col) && (1..=ROWS).contains(&row)).then(|| At::new(row - 1, col - 1))
}

/// A whole column's letters (`B`, `$xfd`) or a whole row's number (`7`), as a range's end: the
/// column, or the row (None: neither).
fn parse_line(s: &str) -> Option<(Option<u32>, Option<u32>)> {
    let s = s.trim();
    let s = s.strip_prefix('$').unwrap_or(s);
    if !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return parse_name(&format!("{s}1")).map(|a| (Some(a.col), None));
    }
    if !s.is_empty() && s.len() <= 7 && s.bytes().all(|b| b.is_ascii_digit()) {
        return parse_name(&format!("A{s}")).map(|a| (None, Some(a.row)));
    }
    None
}

/// A range from the name box: `A1:C5` (either corner first), whole columns `B:D`, whole rows
/// `3:5`, or one cell.
pub fn parse_range(s: &str) -> Option<(At, At)> {
    match s.split_once(':') {
        Some((a, b)) => {
            match (parse_line(a), parse_line(b)) {
                (Some((Some(c1), None)), Some((Some(c2), None))) => return Some((At::new(0, c1.min(c2)), At::new(ROWS - 1, c1.max(c2)))),
                (Some((None, Some(r1))), Some((None, Some(r2)))) => return Some((At::new(r1.min(r2), 0), At::new(r1.max(r2), COLS - 1))),
                _ => {}
            }
            let (a, b) = (parse_name(a)?, parse_name(b)?);
            Some((At::new(a.row.min(b.row), a.col.min(b.col)), At::new(a.row.max(b.row), a.col.max(b.col))))
        }
        None => parse_name(s).map(|a| (a, a)),
    }
}

/// Where a cell's words sit across it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Where a cell's words sit up and down (a sheet's are at the bottom unless it says).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VAlign {
    Top,
    Center,
    #[default]
    Bottom,
}

/// One side's line of a cell's border: how thick (1 thin, 2 medium, 3 thick), its colour,
/// whether it is two thin lines, and its dashes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Line {
    pub weight: u8,
    pub color: Rgb,
    pub double: bool,
    /// Pixels drawn, then left, then drawn... along the line, again and again (`[4, 2]` a dash
    /// line; a spreadsheet's dotted, dash-dot, hair lines); empty: a solid line. Counted from the
    /// sheet's edge, not the cell's, so the dashes of a row of cells meet as one line.
    pub dash: &'static [u8],
}

impl Line {
    pub fn new(weight: u8, color: Rgb) -> Line {
        Line { weight: weight.clamp(1, 3), color, double: false, dash: &[] }
    }

    /// The same line in dashes ([`Line::dash`]).
    pub fn dashed(mut self, dash: &'static [u8]) -> Line {
        self.dash = dash;
        self
    }
}

/// The pieces `from`..`to` of a line drawn in `dash` runs (on, off, on...) counted from 0: each
/// (start, length). A pattern of only zeros, or none, is solid. At most one piece per pixel, so a
/// line never costs more than its length.
pub fn dash_pieces(from: i32, to: i32, dash: &[u8]) -> Vec<(i32, i32)> {
    let period: i32 = dash.iter().map(|&d| i32::from(d)).sum();
    if dash.is_empty() || period == 0 || dash.iter().step_by(2).all(|&d| d == 0) {
        return if to > from { vec![(from, to - from)] } else { Vec::new() };
    }
    let mut out = Vec::new();
    let mut t = from - from.rem_euclid(period);
    while t < to {
        for (i, &d) in dash.iter().enumerate() {
            let d = i32::from(d);
            if i % 2 == 0 && d > 0 {
                let (a, b) = (t.max(from), (t + d).min(to));
                if b > a {
                    out.push((a, b - a));
                }
            }
            t += d;
        }
    }
    out
}

/// A cell's border: a line on each side, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lines {
    pub left: Option<Line>,
    pub right: Option<Line>,
    pub top: Option<Line>,
    pub bottom: Option<Line>,
}

impl Lines {
    pub fn is_none(&self) -> bool {
        self.left.is_none() && self.right.is_none() && self.top.is_none() && self.bottom.is_none()
    }
}

/// What a cell shows, as the program says ([`Cells::shown`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    /// The words shown (a number as its format shows it).
    pub text: String,
    pub align: Align,
    pub bold: bool,
    /// Slanted ([`Painter::text_styled`]: a painter with no slanted face draws it upright).
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// The words' size in pixels; none: the grid's ([`cell_size`]).
    pub size: Option<f32>,
    /// The font face (`Sarabun`, `Tahoma`); none: the painter's own.
    pub face: Option<String>,
    /// The words' colour; none: the paper's ink.
    pub color: Option<Rgb>,
    /// The cell's fill; none: the paper.
    pub fill: Option<Rgb>,
    /// A number: too wide for its column it shows `#` across the cell, never a part of it.
    pub number: bool,
    pub valign: VAlign,
    /// The words broken into lines inside the cell (never running over its neighbours).
    pub wrap: bool,
    /// Steps of indent from the side the words sit at (about ten pixels each).
    pub indent: u8,
    pub border: Lines,
    /// A data bar under the words (a conditional format's; [`Bar`]).
    pub bar: Option<Bar>,
    /// An icon at the cell's left (a conditional format's icon set; [`Icon`]); the words make room.
    pub icon: Option<Icon>,
}

impl Shown {
    /// Words at the left.
    pub fn text(s: impl Into<String>) -> Shown {
        Shown { text: s.into(), ..Shown::default() }
    }
    /// A number's words at the right.
    pub fn number(s: impl Into<String>) -> Shown {
        Shown { text: s.into(), align: Align::Right, number: true, ..Shown::default() }
    }
}

/// The program's cells, asked only for those in view: a sheet need not be in memory as a grid.
pub trait Cells {
    /// What cell `at` shows; None when it is empty.
    fn shown(&self, at: At) -> Option<Shown>;
    /// Whether `at` holds anything (Ctrl and an arrow stop at the data's edges).
    fn filled(&self, at: At) -> bool {
        self.shown(at).is_some_and(|s| !s.text.is_empty())
    }
    /// The last row and the last column that hold anything (Ctrl+End); 0, 0 when none.
    fn extent(&self) -> At;
    /// What a cell holds to be typed over (F2, a double click): its formula or its value as typed.
    fn source(&self, at: At) -> String {
        self.shown(at).map(|s| s.text).unwrap_or_default()
    }
}

/// No cells at all (Studio's designer, a grid not filled yet).
pub struct NoCells;

impl Cells for NoCells {
    fn shown(&self, _: At) -> Option<Shown> {
        None
    }
    fn extent(&self) -> At {
        At::default()
    }
}

/// A key for the grid (the program turns its window's keys into these).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridKey {
    Char(char),
    Enter,
    Tab,
    Backspace,
    Delete,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Alt+PageUp, Alt+PageDown: a screen to the left or right (a spreadsheet's).
    PageLeft,
    PageRight,
    /// F2: the active cell's words to change, the arrows moving in them.
    F2,
    /// Ctrl+A: the whole sheet chosen.
    All,
}

/// What a key or a press did, for the program to follow.
#[derive(Debug, Clone, PartialEq)]
pub enum Did {
    Nothing,
    /// The active cell or the cells chosen changed (the name box, the formula bar, the sums).
    Moved,
    /// Typing began in the active cell (the formula bar shows the box's words).
    Began,
    /// The words in the box changed.
    Typed,
    /// What was typed in cell `at` is to be kept; the grid has moved on already (Enter: down).
    Commit { at: At, text: String },
    /// Typing was given up (Escape): the cell is as it was.
    Cancelled,
    /// Delete: the cells chosen are to be emptied.
    Clear,
    /// Only the view moved.
    Scrolled,
    /// A column's width or a row's height changed ([`Grid::widths`], [`Grid::heights`]).
    Sized,
    /// A filter button was pressed: its header row and column, and where the button is (the list
    /// opens under it). The row tells the sheet's filter ([`Grid::filter`]) from a table's
    /// ([`Grid::filters`]).
    FilterButton { row: u32, col: u32, at: crate::Rect },
    /// The drop arrow of a cell with a list ([`Grid::list_button`]) was pressed: the cell, and
    /// where the arrow is (the list opens under the cell).
    ListButton { at: At, rect: crate::Rect },
}

/// The box typed in over a cell.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Editing {
    pub at: At,
    pub edit: Edit,
    /// Begun by typing: the arrows end it and move, as a spreadsheet's Enter mode. Begun with F2
    /// or a double click (false): the arrows move in the words.
    pub arrows_move: bool,
}

/// What the pointer is held on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    Cells,
    Cols,
    Rows,
    /// A column's right edge: its width at the press, and where the press was.
    ColEdge { col: u32, x0: i32, w0: i32 },
    RowEdge { row: u32, y0: i32, h0: i32 },
    /// A scroll bar's thumb: where the press was, the first row or column then, and the bar's span.
    VThumb { y0: i32, top0: u32, span: u32 },
    HThumb { x0: i32, left0: u32, span: u32 },
    /// The fill handle: the cells it reaches are [`Grid::fill`].
    Fill,
}

/// A part of the grid under the pointer ([`Grid::hit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Cell(At),
    /// A column's heading (its letters), a row's heading (its number).
    Col(u32),
    Row(u32),
    /// The corner above the row numbers: the whole sheet.
    Corner,
    /// A column's right edge in the headings, a row's bottom edge.
    ColEdge(u32),
    RowEdge(u32),
    VThumb,
    /// The vertical bar's track above (false) or below (true) its thumb.
    VTrack(bool),
    HThumb,
    HTrack(bool),
    /// A filter button in a header row: its cell.
    Filter(At),
    /// The fill handle at the choice's corner.
    Fill,
    /// The drop arrow beside a cell with a list.
    List,
    None,
}

/// An AutoFilter's buttons as a spreadsheet draws them ([`Grid::filter`]): one in each cell of the
/// header row from `first` to `last`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Filter {
    pub row: u32,
    pub first: u32,
    pub last: u32,
    /// The last row of the data under the header: its rows' numbers are blue while a filter is in force.
    pub end: u32,
    /// The columns with a filter in force: their button shows a funnel.
    pub on: BTreeSet<u32>,
    /// The column the data was sorted by, and whether up (A to Z): its button shows an arrow.
    pub sorted: Option<(u32, bool)>,
}

/// The least and the most zoom, in per cent.
pub const ZOOM_MIN: u16 = 10;
pub const ZOOM_MAX: u16 = 400;

/// A grid's state (in [`crate::Live::grids`]): where it is scrolled, the cells chosen, the
/// columns' and rows' sizes that differ from the rest, what is being typed.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    /// How many rows and columns the sheet has (a spreadsheet's are [`ROWS`] and [`COLS`]).
    pub rows: u32,
    pub cols: u32,
    /// The first row and column in view.
    pub top: u32,
    pub left: u32,
    /// The active cell (where typing goes), and the cells chosen: from `anchor` to `end`, the
    /// active cell among them.
    pub active: At,
    pub anchor: At,
    pub end: At,
    /// Widths and heights that differ from [`Grid::col_w`] and [`Grid::row_h`], in pixels.
    pub widths: BTreeMap<u32, i32>,
    pub heights: BTreeMap<u32, i32>,
    pub col_w: i32,
    pub row_h: i32,
    /// The program's last row and column with data ([`Cells::extent`]): how far the scroll bars reach.
    pub extent: At,
    pub editing: Option<Editing>,
    pub gridlines: bool,
    pub drag: Option<Drag>,
    /// The last press on a cell and when (a second one soon after on the same cell types in it).
    pub last_press: Option<(At, std::time::Instant)>,
    /// The column Tab began from along a row: Enter goes on to the next row in that column, as a
    /// spreadsheet's data entry does (A1 Tab B1 Tab C1 Enter: A2). Any other move forgets it.
    pub tab_from: Option<u32>,
    /// Merged ranges (first and last cell): each drawn as one cell with its first cell's words,
    /// chosen whole, passed over by the arrows. The program keeps them as its sheet has them.
    pub merges: Vec<(At, At)>,
    /// How many rows at the top and columns at the left are frozen (0, 0: none): they stay in
    /// view while the rest scrolls ([`Grid::freeze`]).
    pub frozen: At,
    /// An AutoFilter's buttons, if the sheet has one.
    pub filter: Option<Filter>,
    /// More rows of filter buttons, each its own (a spreadsheet's tables: each table's header row
    /// has its AutoFilter). Drawn and pressed as [`Grid::filter`]'s; only those in view are drawn.
    pub filters: Vec<Filter>,
    /// How big the sheet is drawn, in per cent (100: as the program's sizes say).
    pub zoom: u16,
    /// While the fill handle is dragged: the cells it reaches (the choice grown, or shrunk to clear).
    pub fill: Option<(At, At)>,
    /// A fill dragged and let go: the cells chosen and the cells the fill reaches, for the program
    /// to fill ([`Grid::take_fill`]).
    pub filled: Option<((At, At), (At, At))>,
    /// When the fill handle was last pressed (a second press soon after fills down as far as the
    /// column beside goes).
    pub last_fill_press: Option<std::time::Instant>,
    /// The cell whose drop arrow shows at its right (a validation's list; the program sets it
    /// to the active cell when that cell has one).
    pub list_button: Option<At>,
    /// Cells ringed in red (values that fail their validation).
    pub circles: Vec<At>,
    /// A message beside a cell (a validation's input message).
    pub tip: Option<Tip>,
    /// The cells copied or cut, framed by moving dashes (a spreadsheet's "marching ants") until the
    /// program clears it (Escape, typing, a paste of cut cells). Drawn only where it is in view.
    pub copied: Option<(At, At)>,
}

impl Default for Grid {
    fn default() -> Grid {
        Grid {
            rows: ROWS,
            cols: COLS,
            top: 0,
            left: 0,
            active: At::default(),
            anchor: At::default(),
            end: At::default(),
            widths: BTreeMap::new(),
            heights: BTreeMap::new(),
            col_w: COL_W,
            row_h: ROW_H,
            extent: At::default(),
            editing: None,
            gridlines: true,
            drag: None,
            last_press: None,
            tab_from: None,
            merges: Vec::new(),
            frozen: At::default(),
            filter: None,
            filters: Vec::new(),
            zoom: 100,
            fill: None,
            filled: None,
            last_fill_press: None,
            list_button: None,
            circles: Vec::new(),
            tip: None,
            copied: None,
        }
    }
}

/// A painter that measures words as 7 pixels a letter (marks none) and draws nothing: the box's
/// keys need caret stops, not a screen.
pub(crate) struct Plain;

impl Painter for Plain {
    fn fill(&mut self, _: Rect, _: u32) {}
    fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
    fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
    fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: Rgb, bold: bool) -> f32 {
        self.width(s, size, bold)
    }
    fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
        edit::plain_stops(s).len().saturating_sub(1) as f32 * 7.0
    }
    fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
}

/// The size of the words in cells, and in the headings.
pub fn cell_size() -> f32 {
    desktop::or_own(14.0)
}

pub fn head_size() -> f32 {
    desktop::or_own(12.0)
}

/// Lines and paper: the gridlines, the headings' fill and their lines.
const PAPER: Rgb = (255, 255, 255);
const INK: Rgb = (24, 24, 27);
const GRIDLINE: Rgb = (222, 225, 229);

impl Grid {
    /// A column's width on the screen in pixels, zoomed (0: hidden).
    pub fn width(&self, col: u32) -> i32 {
        self.zoomed(self.own_width(col))
    }

    /// A row's height on the screen in pixels, zoomed (0: hidden).
    pub fn height(&self, row: u32) -> i32 {
        self.zoomed(self.own_height(row))
    }

    /// A column's width as the program gave it (at 100 per cent).
    pub fn own_width(&self, col: u32) -> i32 {
        self.widths.get(&col).copied().unwrap_or(self.col_w)
    }

    pub fn own_height(&self, row: u32) -> i32 {
        self.heights.get(&row).copied().unwrap_or(self.row_h)
    }

    /// A size at 100 per cent as it is drawn at the zoom (a size not 0 stays at least 1).
    pub fn zoomed(&self, px: i32) -> i32 {
        if px <= 0 || self.zoom == 100 {
            return px.max(0);
        }
        ((i64::from(px) * i64::from(self.zoom) + 50) / 100).clamp(1, i64::from(i32::MAX / 4)) as i32
    }

    /// A size on the screen back at 100 per cent.
    pub fn unzoomed(&self, px: i32) -> i32 {
        if self.zoom == 100 {
            return px;
        }
        ((i64::from(px) * 100 + i64::from(self.zoom) / 2) / i64::from(self.zoom.max(1))) as i32
    }

    /// The zoom as a factor (1.0 at 100 per cent).
    pub fn scale(&self) -> f32 {
        f32::from(self.zoom.clamp(ZOOM_MIN, ZOOM_MAX)) / 100.0
    }

    /// Zooms to `pct` per cent (kept from [`ZOOM_MIN`] to [`ZOOM_MAX`]); the active cell stays in
    /// view. True when the zoom changed.
    pub fn set_zoom(&mut self, r: Rect, pct: u16) -> bool {
        let z = pct.clamp(ZOOM_MIN, ZOOM_MAX);
        if z == self.zoom {
            return false;
        }
        self.zoom = z;
        self.show(r, self.active);
        true
    }

    /// The wheel with Ctrl: ten per cent a notch (up: bigger).
    pub fn zoom_by(&mut self, r: Rect, notches: i32) -> bool {
        let z = (i32::from(self.zoom) - notches.clamp(-40, 40) * 10).clamp(i32::from(ZOOM_MIN), i32::from(ZOOM_MAX));
        self.set_zoom(r, z as u16)
    }

    /// The last row a double click on the fill handle of `a`..`b` fills down to: the column on its
    /// left, else on its right, read down from the row under the choice while it has something; it
    /// stops before a cell that already has something in the columns filled. None when neither
    /// column has anything under the choice's last row.
    pub fn fill_down_end(&self, a: At, b: At, cells: &dyn Cells) -> Option<u32> {
        let next = b.row.checked_add(1).filter(|&r| r < self.rows)?;
        let beside = [a.col.checked_sub(1), b.col.checked_add(1).filter(|&c| c < self.cols)];
        let c = beside.into_iter().flatten().find(|&c| cells.filled(At::new(next, c)))?;
        let taken = |r: u32| (a.col..=b.col).any(|col| cells.filled(At::new(r, col)));
        if taken(next) {
            return None;
        }
        let mut end = next;
        while end + 1 < self.rows && cells.filled(At::new(end + 1, c)) && !taken(end + 1) {
            end += 1;
        }
        Some(end)
    }

    /// The fill dragged and let go, taken (once).
    pub fn take_fill(&mut self) -> Option<((At, At), (At, At))> {
        self.filled.take()
    }

    /// Sets a column's width (kept between 0 and [`MAX_W`]); the usual width is not kept apart.
    pub fn set_width(&mut self, col: u32, w: i32) {
        let w = w.clamp(0, MAX_W);
        if w == self.col_w {
            self.widths.remove(&col);
        } else if col < self.cols {
            self.widths.insert(col, w);
        }
    }

    /// Sets a row's height (kept between 0 and [`MAX_H`]).
    pub fn set_height(&mut self, row: u32, h: i32) {
        let h = h.clamp(0, MAX_H);
        if h == self.row_h {
            self.heights.remove(&row);
        } else if row < self.rows {
            self.heights.insert(row, h);
        }
    }

    /// The headings' height.
    pub fn head_h(&self) -> i32 {
        self.zoomed(desktop::room(20)).max(14)
    }

    /// The row numbers' width: room for the digits of the last row in view (1,048,576's seven).
    pub fn head_w(&self, r: Rect) -> i32 {
        let last = (u64::from(self.top) + (r.h.max(0) / self.row_h.max(1)) as u64 + 2).min(u64::from(self.rows.max(1)));
        let digits = last.to_string().len().max(2) as i32;
        self.zoomed(desktop::room(7 * digits + 14)).max(20)
    }

    /// Where the cells are in the grid at `r`: below the headings, beside the row numbers, inside
    /// the scroll bars.
    pub fn cells_rect(&self, r: Rect) -> Rect {
        let (hw, hh) = (self.head_w(r), self.head_h());
        Rect::new(r.x + hw, r.y + hh, (r.w - hw - BAR).max(0), (r.h - hh - BAR).max(0))
    }

    /// The vertical scroll bar's place, and the horizontal one's.
    pub fn vbar(&self, r: Rect) -> Rect {
        let hh = self.head_h();
        Rect::new(r.right() - BAR, r.y + hh, BAR, (r.h - hh - BAR).max(0))
    }

    pub fn hbar(&self, r: Rect) -> Rect {
        let hw = self.head_w(r);
        Rect::new(r.x + hw, r.bottom() - BAR, (r.w - hw - BAR).max(0), BAR)
    }

    /// Runs of columns or rows from `from` across `len` pixels: each one's index, its offset from
    /// the start, its size; hidden ones (size 0) passed, at most [`SCAN`] looks past the view.
    fn run(from: u32, limit: u32, len: i32, size: &dyn Fn(u32) -> i32) -> Vec<(u32, i32, i32)> {
        let mut out = Vec::new();
        let (mut i, mut at, mut looked) = (from, 0i32, 0u32);
        while i < limit && at < len && looked < SCAN {
            let s = size(i);
            if s > 0 {
                out.push((i, at, s));
                at = at.saturating_add(s);
            }
            i += 1;
            looked += 1;
        }
        out
    }

    /// The columns in view at `r`: each its index, its left edge on the screen and its width (the
    /// last may run past the edge). The frozen ones come first, then those from `left`.
    pub fn cols_in_view(&self, r: Rect) -> Vec<(u32, i32, i32)> {
        let c = self.cells_rect(r);
        Grid::frozen_run(self.frozen.col.min(self.cols), self.left, self.cols, c.w, &|i| self.width(i)).into_iter().map(|(i, at, w)| (i, c.x + at, w)).collect()
    }

    /// The rows in view at `r`: each its index, its top on the screen and its height.
    pub fn rows_in_view(&self, r: Rect) -> Vec<(u32, i32, i32)> {
        let c = self.cells_rect(r);
        Grid::frozen_run(self.frozen.row.min(self.rows), self.top, self.rows, c.h, &|i| self.height(i)).into_iter().map(|(i, at, h)| (i, c.y + at, h)).collect()
    }

    /// The frozen ones (0 to `fixed`) then the rest from `first` (never before `fixed`) across
    /// `len` pixels.
    fn frozen_run(fixed: u32, first: u32, limit: u32, len: i32, size: &dyn Fn(u32) -> i32) -> Vec<(u32, i32, i32)> {
        let mut out = Grid::run(0, fixed, len, size);
        let used = out.last().map_or(0, |(_, at, s)| at + s);
        out.extend(Grid::run(first.max(fixed), limit, len - used, size).into_iter().map(|(i, at, s)| (i, used + at, s)));
        out
    }

    /// The pixels the frozen rows (or columns) take, as far as `len`.
    fn frozen_px(fixed: u32, len: i32, size: &dyn Fn(u32) -> i32) -> i32 {
        Grid::run(0, fixed, len, size).last().map_or(0, |(_, at, s)| at + s)
    }

    /// Freezes `rows` rows at the top and `cols` columns at the left (0, 0 unfreezes); the view
    /// scrolls on from there.
    pub fn freeze(&mut self, rows: u32, cols: u32) {
        self.frozen = At::new(rows.min(self.rows.saturating_sub(1)), cols.min(self.cols.saturating_sub(1)));
        self.top = self.top.max(self.frozen.row);
        self.left = self.left.max(self.frozen.col);
    }

    /// The merged range that holds `at`, if any.
    pub fn merge_at(&self, at: At) -> Option<(At, At)> {
        self.merges.iter().copied().find(|(a, b)| (a.row..=b.row).contains(&at.row) && (a.col..=b.col).contains(&at.col))
    }

    /// The choice grown to hold every merged range it touches (a merge that crosses another
    /// grows it again: at most 64 rounds), its anchor kept at its own corner.
    fn cover(&mut self) {
        if self.merges.is_empty() {
            return;
        }
        let (mut a, mut b) = self.selection();
        for _ in 0..64 {
            let mut grown = false;
            for (m0, m1) in &self.merges {
                let touches = m0.row <= b.row && m1.row >= a.row && m0.col <= b.col && m1.col >= a.col;
                if touches && (m0.row < a.row || m0.col < a.col || m1.row > b.row || m1.col > b.col) {
                    a = At::new(a.row.min(m0.row), a.col.min(m0.col));
                    b = At::new(b.row.max(m1.row), b.col.max(m1.col));
                    grown = true;
                }
            }
            if !grown {
                break;
            }
        }
        let (down, right) = (self.end.row >= self.anchor.row, self.end.col >= self.anchor.col);
        self.anchor = At::new(if down { a.row } else { b.row }, if right { a.col } else { b.col });
        self.end = At::new(if down { b.row } else { a.row }, if right { b.col } else { a.col });
        if let Some((m0, _)) = self.merge_at(self.active) {
            self.active = m0;
        }
    }

    /// Where the cell at `at` is drawn: its merged range's whole rectangle (a part of which may lie
    /// outside the view), else the cell's own.
    pub fn area_rect(&self, r: Rect, at: At) -> Option<Rect> {
        match self.merge_at(at) {
            Some((a, b)) => merge_rect(r, self, a, b),
            None => self.cell_rect(r, at),
        }
    }

    /// How many rows fit whole in the view (at least 1): a page for Page Up and Page Down.
    pub fn page_rows(&self, r: Rect) -> u32 {
        let c = self.cells_rect(r);
        let rows = self.rows_in_view(r);
        (rows.iter().filter(|(_, y, h)| y + h <= c.bottom()).count() as u32).max(1)
    }

    fn page_cols(&self, r: Rect) -> u32 {
        let c = self.cells_rect(r);
        (self.cols_in_view(r).iter().filter(|(_, x, w)| x + w <= c.right()).count() as u32).max(1)
    }

    /// Where cell `at` is on the screen, when its row and column are in view.
    pub fn cell_rect(&self, r: Rect, at: At) -> Option<Rect> {
        let (_, x, w) = self.cols_in_view(r).into_iter().find(|(c, _, _)| *c == at.col)?;
        let (_, y, h) = self.rows_in_view(r).into_iter().find(|(rw, _, _)| *rw == at.row)?;
        Some(Rect::new(x, y, w, h))
    }

    /// The cells chosen: their first (top left) and last (bottom right) corners.
    pub fn selection(&self) -> (At, At) {
        let (a, e) = (self.anchor, self.end);
        (At::new(a.row.min(e.row), a.col.min(e.col)), At::new(a.row.max(e.row), a.col.max(e.col)))
    }

    /// Whether more than the active cell is chosen.
    pub fn many(&self) -> bool {
        self.anchor != self.end
    }

    /// Whether cell `at` is among those chosen.
    pub fn chosen(&self, at: At) -> bool {
        let (a, b) = self.selection();
        (a.row..=b.row).contains(&at.row) && (a.col..=b.col).contains(&at.col)
    }

    /// Whether whole columns are chosen (every row), and whole rows.
    pub fn whole_cols(&self) -> bool {
        let (a, b) = self.selection();
        a.row == 0 && b.row + 1 >= self.rows
    }

    pub fn whole_rows(&self) -> bool {
        let (a, b) = self.selection();
        a.col == 0 && b.col + 1 >= self.cols
    }

    fn clamp(&self, at: At) -> At {
        At::new(at.row.min(self.rows.saturating_sub(1)), at.col.min(self.cols.saturating_sub(1)))
    }

    /// The active cell (and the choice) to `at`, scrolled to show it.
    pub fn go(&mut self, r: Rect, at: At) {
        let at = self.clamp(at);
        self.active = at;
        self.anchor = at;
        self.end = at;
        self.cover();
        self.show(r, at);
    }

    /// Chooses from `first` to `last` (the name box's `A1:C5`), the active cell at `first`.
    pub fn choose(&mut self, r: Rect, first: At, last: At) {
        let (first, last) = (self.clamp(first), self.clamp(last));
        self.active = first;
        self.anchor = first;
        self.end = last;
        self.cover();
        self.show(r, first);
    }

    /// Scrolls so cell `at` is in view, whole when it fits.
    pub fn show(&mut self, r: Rect, at: At) {
        let c = self.cells_rect(r);
        let (fr, fc) = (self.frozen.row, self.frozen.col);
        // a frozen row or column is always in view; the rest scroll in what the frozen ones leave
        if at.row >= fr {
            let room = c.h - Grid::frozen_px(fr, c.h, &|i| self.height(i));
            self.top = Grid::bring(self.top.max(fr), at.row, room, &|i| self.height(i)).max(fr);
        }
        if at.col >= fc {
            let room = c.w - Grid::frozen_px(fc, c.w, &|i| self.width(i));
            self.left = Grid::bring(self.left.max(fc), at.col, room, &|i| self.width(i)).max(fc);
        }
    }

    /// The first index in view so that `want` shows, from `first`: unchanged when it shows already.
    fn bring(first: u32, want: u32, len: i32, size: &dyn Fn(u32) -> i32) -> u32 {
        if want < first {
            return want;
        }
        // does it end inside the view from where it is?
        let mut at = 0i32;
        let mut i = first;
        while i <= want && i - first < SCAN {
            at = at.saturating_add(size(i));
            if at > len {
                break;
            }
            i += 1;
        }
        if i > want {
            return first;
        }
        // put it last in view: back from it as long as the ones before fit too
        let mut t = want;
        let mut room = size(want);
        while t > 0 && want - t < SCAN {
            let s = size(t - 1);
            if room.saturating_add(s) > len {
                break;
            }
            room += s;
            t -= 1;
        }
        t
    }

    /// The wheel: `lines` notches (down when positive), three rows each, never past the last row.
    pub fn wheel(&mut self, lines: i32) {
        let to = i64::from(self.top) + i64::from(lines) * 3;
        self.top = to.clamp(i64::from(self.frozen.row), i64::from(self.rows.saturating_sub(1)).max(i64::from(self.frozen.row))) as u32;
    }

    /// The rows the vertical bar spans: the data, the view and a view more (a spreadsheet's bar
    /// grows as one scrolls on), never past the sheet.
    pub fn v_span(&self, r: Rect) -> u32 {
        let view = self.page_rows(r);
        let far = self.extent.row.max(self.active.row).max(self.end.row).saturating_add(1).max(self.top.saturating_add(view));
        far.saturating_add(view).min(self.rows).max(1)
    }

    pub fn h_span(&self, r: Rect) -> u32 {
        let view = self.page_cols(r);
        let far = self.extent.col.max(self.active.col).max(self.end.col).saturating_add(1).max(self.left.saturating_add(view));
        far.saturating_add(view).min(self.cols).max(1)
    }

    /// A bar's thumb in its track: `first` of `span`, `view` in view.
    fn thumb(track: Rect, vertical: bool, first: u32, span: u32, view: u32) -> Rect {
        let len = if vertical { track.h } else { track.w };
        let t = ((i64::from(len) * i64::from(view)) / i64::from(span.max(1))).clamp(18.min(i64::from(len)), i64::from(len)) as i32;
        let room = (len - t).max(0);
        let moved = span.saturating_sub(view).max(1);
        let at = ((i64::from(room) * i64::from(first.min(moved))) / i64::from(moved)) as i32;
        if vertical {
            Rect::new(track.x + 2, track.y + at, track.w - 4, t)
        } else {
            Rect::new(track.x + at, track.y + 2, t, track.h - 4)
        }
    }

    /// The vertical bar's thumb, and the horizontal one's.
    pub fn vthumb(&self, r: Rect) -> Rect {
        Grid::thumb(self.vbar(r), true, self.top, self.v_span(r), self.page_rows(r))
    }

    pub fn hthumb(&self, r: Rect) -> Rect {
        Grid::thumb(self.hbar(r), false, self.left, self.h_span(r), self.page_cols(r))
    }

    /// What is under the pointer at (x, y) in the grid at `r`.
    pub fn hit(&self, r: Rect, x: i32, y: i32) -> Part {
        if !r.contains(x, y) {
            return Part::None;
        }
        let c = self.cells_rect(r);
        let (vb, hb) = (self.vbar(r), self.hbar(r));
        if vb.contains(x, y) {
            let t = self.vthumb(r);
            return if t.contains(x, y) { Part::VThumb } else { Part::VTrack(y >= t.bottom()) };
        }
        if hb.contains(x, y) {
            let t = self.hthumb(r);
            return if t.contains(x, y) { Part::HThumb } else { Part::HTrack(x >= t.right()) };
        }
        if c.contains(x, y) {
            if self.editing.is_none() && self.list_button_rect(r).is_some_and(|b| b.contains(x, y)) {
                return Part::List;
            }
            if let Some(at) = self.cell_at(r, x, y) {
                if self.filter_button_at(r, at).is_some_and(|b| b.contains(x, y)) {
                    return Part::Filter(at);
                }
            }
            if self.editing.is_none() && self.fill_handle(r).is_some_and(|h| h.contains(x, y)) {
                return Part::Fill;
            }
        }
        if y < c.y && x < c.x {
            return Part::Corner;
        }
        if y < c.y {
            let cols = self.cols_in_view(r);
            // an edge: 3 pixels either side of a column's right edge
            if let Some((i, _, _)) = cols.iter().find(|(_, cx, w)| (x - (cx + w)).abs() <= 3) {
                return Part::ColEdge(*i);
            }
            return cols.iter().find(|(_, cx, w)| x >= *cx && x < cx + w).map_or(Part::None, |(i, _, _)| Part::Col(*i));
        }
        if x < c.x {
            let rows = self.rows_in_view(r);
            if let Some((i, _, _)) = rows.iter().find(|(_, ry, h)| (y - (ry + h)).abs() <= 2) {
                return Part::RowEdge(*i);
            }
            return rows.iter().find(|(_, ry, h)| y >= *ry && y < ry + h).map_or(Part::None, |(i, _, _)| Part::Row(*i));
        }
        self.cell_at(r, x, y).map_or(Part::None, Part::Cell)
    }

    /// The cell at (x, y) in the cells' place, if one is there.
    pub fn cell_at(&self, r: Rect, x: i32, y: i32) -> Option<At> {
        let col = self.cols_in_view(r).into_iter().find(|(_, cx, w)| x >= *cx && x < cx + w)?.0;
        let row = self.rows_in_view(r).into_iter().find(|(_, ry, h)| y >= *ry && y < ry + h)?.0;
        Some(At::new(row, col))
    }

    /// Where the filter button of column `col` is (in the header row's cell, at its right), when
    /// that cell is in view.
    pub fn filter_button(&self, r: Rect, col: u32) -> Option<Rect> {
        let f = self.filter.as_ref().filter(|f| (f.first..=f.last).contains(&col))?;
        self.filter_button_at(r, At::new(f.row, col))
    }

    /// The filter (the sheet's or a table's) whose header row holds cell `at`.
    pub fn filter_of(&self, at: At) -> Option<&Filter> {
        self.filter.iter().chain(self.filters.iter()).find(|f| f.row == at.row && (f.first..=f.last).contains(&at.col))
    }

    /// Where the filter button of header cell `at` is (any filter's: [`Grid::filter`] or one of
    /// [`Grid::filters`]), when that cell is in view.
    pub fn filter_button_at(&self, r: Rect, at: At) -> Option<Rect> {
        self.filter_of(at)?;
        let cell = self.cell_rect(r, at)?;
        let s = (cell.h - 3).min(17).min(cell.w - 2);
        (s >= 6).then(|| Rect::new(cell.right() - 1 - s, cell.bottom() - 1 - s, s, s))
    }

    /// The fill handle: the small square at the choice's last corner, when that corner is in view.
    pub fn fill_handle(&self, r: Rect) -> Option<Rect> {
        let (a, b) = self.selection();
        let s = span_rect(r, self, a, b)?;
        let corner = self.merge_at(b).map_or(b, |m| m.1);
        if !self.rows_in_view(r).iter().any(|t| t.0 == corner.row) || !self.cols_in_view(r).iter().any(|t| t.0 == corner.col) {
            return None;
        }
        // the square drawn is 7 pixels; the place a press takes it stops a little short of the
        // next cell's words (a press 3 pixels into the cell beside is that cell)
        Some(Rect::new(s.right() - 3, s.bottom() - 3, 6, 6))
    }

    /// The cell nearest (x, y), even outside the cells (a drag past the edge): the first or last in
    /// view on that side.
    fn nearest(&self, r: Rect, x: i32, y: i32) -> At {
        let c = self.cells_rect(r);
        let cols = self.cols_in_view(r);
        let rows = self.rows_in_view(r);
        let col = if x < c.x { cols.first().map(|t| t.0) } else { cols.iter().find(|(_, cx, w)| x < cx + w).or(cols.last()).map(|t| t.0) };
        let row = if y < c.y { rows.first().map(|t| t.0) } else { rows.iter().find(|(_, ry, h)| y < ry + h).or(rows.last()).map(|t| t.0) };
        At::new(row.unwrap_or(self.top), col.unwrap_or(self.left))
    }

    // ---- typing in a cell ----

    /// Typing begins in the active cell with `text`, the caret at its end (`arrows_move`: begun by
    /// typing, the arrows end it).
    pub fn begin(&mut self, text: &str, arrows_move: bool) {
        self.editing = Some(Editing { at: self.active, edit: Edit::new(text), arrows_move });
    }

    /// What is typed ends: the cell and its words, for the program to keep.
    pub fn commit(&mut self) -> Option<(At, String)> {
        self.editing.take().map(|e| (e.at, e.edit.text))
    }

    /// What is typed is given up.
    pub fn cancel(&mut self) -> bool {
        self.editing.take().is_some()
    }

    /// The words being typed, if any.
    pub fn typing(&self) -> Option<&str> {
        self.editing.as_ref().map(|e| e.edit.text.as_str())
    }

    // ---- keys ----

    /// The next place from `at` one step (dr, dc) away, None at the sheet's edge.
    fn step(&self, at: At, dr: i32, dc: i32) -> Option<At> {
        let row = i64::from(at.row) + i64::from(dr);
        let col = i64::from(at.col) + i64::from(dc);
        (row >= 0 && col >= 0 && row < i64::from(self.rows) && col < i64::from(self.cols)).then(|| At::new(row as u32, col as u32))
    }

    /// The cell on the far side of `at`'s merged range going (dr, dc): a step from there leaves
    /// the range (`at` itself when it is in none).
    fn beyond(&self, at: At, dr: i32, dc: i32) -> At {
        let Some((a, b)) = self.merge_at(at) else { return at };
        match (dr, dc) {
            (1, _) => At::new(b.row, at.col),
            (-1, _) => At::new(a.row, at.col),
            (_, 1) => At::new(at.row, b.col),
            (_, -1) => At::new(at.row, a.col),
            _ => at,
        }
    }

    /// Ctrl and an arrow from `from`: along a run of filled cells to its last one, else to the next
    /// filled cell, else to the sheet's edge. Never looks past the data's extent cell by cell: past
    /// it there is nothing, so the edge.
    pub fn edge(&self, from: At, dr: i32, dc: i32, cells: &dyn Cells) -> At {
        let ext = cells.extent();
        let sheet_edge = |a: At| -> At {
            match (dr, dc) {
                (1, _) => At::new(self.rows.saturating_sub(1), a.col),
                (-1, _) => At::new(0, a.col),
                (_, 1) => At::new(a.row, self.cols.saturating_sub(1)),
                _ => At::new(a.row, 0),
            }
        };
        let past = |a: At| -> bool {
            match (dr, dc) {
                (1, _) => a.row >= ext.row,
                (_, 1) => a.col >= ext.col,
                _ => false,
            }
        };
        let Some(next) = self.step(from, dr, dc) else { return from };
        if cells.filled(from) && cells.filled(next) {
            let mut cur = next;
            while let Some(n) = self.step(cur, dr, dc) {
                if !cells.filled(n) {
                    break;
                }
                cur = n;
            }
            return cur;
        }
        let mut cur = next;
        // above or left of the data from beyond it: straight to the data's last row or column
        match (dr, dc) {
            (-1, _) if cur.row > ext.row => cur.row = ext.row,
            (_, -1) if cur.col > ext.col => cur.col = ext.col,
            _ => {}
        }
        loop {
            if cells.filled(cur) {
                return cur;
            }
            if past(cur) {
                return sheet_edge(cur);
            }
            match self.step(cur, dr, dc) {
                Some(n) => cur = n,
                None => return cur,
            }
        }
    }

    /// A move of the active cell (or, with Shift, of the choice's far corner) to `to`.
    fn move_to(&mut self, r: Rect, to: At, shift: bool) -> Did {
        let to = self.clamp(to);
        if shift {
            self.end = to;
        } else {
            self.active = to;
            self.anchor = to;
            self.end = to;
        }
        self.cover();
        self.show(r, to);
        Did::Moved
    }

    /// A key for the grid at `r` (Shift and Ctrl as held): moving, choosing, typing in a cell.
    pub fn key(&mut self, r: Rect, k: GridKey, shift: bool, ctrl: bool, cells: &dyn Cells) -> Did {
        if self.editing.is_some() {
            return self.edit_key(r, k, shift, ctrl, cells);
        }
        let from = if shift { self.end } else { self.active };
        // Tab's column is kept across Tab and typing, used by Enter, forgotten by any other move
        let tab_from = self.tab_from.take();
        let arrow = |dr: i32, dc: i32, g: &mut Grid| -> Did {
            // out of a merged range from its far side
            let from = g.beyond(from, dr, dc);
            let to = if ctrl { g.edge(from, dr, dc, cells) } else { g.step(from, dr, dc).unwrap_or(from) };
            g.move_to(r, to, shift)
        };
        match k {
            GridKey::Up => arrow(-1, 0, self),
            GridKey::Down => arrow(1, 0, self),
            GridKey::Left => arrow(0, -1, self),
            GridKey::Right => arrow(0, 1, self),
            GridKey::Tab => {
                let dc = if shift { -1 } else { 1 };
                let to = self.step(self.beyond(self.active, 0, dc), 0, dc).unwrap_or(self.active);
                let col = tab_from.unwrap_or(self.active.col);
                let did = self.move_to(r, to, false);
                self.tab_from = Some(col);
                did
            }
            GridKey::Enter => {
                let dr = if shift { -1 } else { 1 };
                let to = self.step(self.beyond(self.active, dr, 0), dr, 0).unwrap_or(self.active);
                let to = if shift { to } else { At::new(to.row, tab_from.unwrap_or(to.col)) };
                self.move_to(r, to, false)
            }
            GridKey::Home if ctrl => self.move_to(r, At::new(0, 0), shift),
            GridKey::Home => self.move_to(r, At::new(from.row, 0), shift),
            GridKey::End if ctrl => {
                let e = cells.extent();
                self.move_to(r, e, shift)
            }
            GridKey::End => {
                let e = cells.extent();
                self.move_to(r, At::new(from.row, e.col), shift)
            }
            GridKey::PageUp | GridKey::PageDown => {
                let n = self.page_rows(r);
                let down = k == GridKey::PageDown;
                let row = if down { from.row.saturating_add(n).min(self.rows.saturating_sub(1)) } else { from.row.saturating_sub(n) };
                self.top = if down { self.top.saturating_add(n).min(self.rows.saturating_sub(1)) } else { self.top.saturating_sub(n).max(self.frozen.row) };
                self.move_to(r, At::new(row, from.col), shift)
            }
            GridKey::PageLeft | GridKey::PageRight => {
                let n = self.page_cols(r);
                let right = k == GridKey::PageRight;
                let last = self.cols.saturating_sub(1);
                let col = if right { from.col.saturating_add(n).min(last) } else { from.col.saturating_sub(n) };
                self.left = if right { self.left.saturating_add(n).min(last) } else { self.left.saturating_sub(n).max(self.frozen.col) };
                self.move_to(r, At::new(from.row, col), shift)
            }
            GridKey::All => {
                self.anchor = At::new(0, 0);
                self.end = At::new(self.rows.saturating_sub(1), self.cols.saturating_sub(1));
                Did::Moved
            }
            // typing begins in the active cell, brought into view
            GridKey::F2 => {
                let s = cells.source(self.active);
                self.begin(&s, false);
                self.show(r, self.active);
                self.tab_from = tab_from;
                Did::Began
            }
            GridKey::Char(c) if !c.is_control() && !ctrl => {
                self.begin(&c.to_string(), true);
                self.show(r, self.active);
                self.tab_from = tab_from;
                Did::Began
            }
            GridKey::Backspace => {
                self.begin("", true);
                self.show(r, self.active);
                self.tab_from = tab_from;
                Did::Began
            }
            GridKey::Delete => {
                self.tab_from = tab_from;
                Did::Clear
            }
            _ => Did::Nothing,
        }
    }

    /// A key while a cell is typed in.
    fn edit_key(&mut self, r: Rect, k: GridKey, shift: bool, ctrl: bool, cells: &dyn Cells) -> Did {
        let arrows_move = self.editing.as_ref().is_some_and(|e| e.arrows_move);
        let ek = match k {
            GridKey::Escape => {
                self.cancel();
                return Did::Cancelled;
            }
            GridKey::Enter | GridKey::Tab => {
                let (at, text) = self.commit().unwrap_or_default();
                // the active cell moves as the key says (Shift: back)
                let _ = self.key(r, k, shift, false, cells);
                return Did::Commit { at, text };
            }
            GridKey::Up | GridKey::Down | GridKey::Left | GridKey::Right if arrows_move => {
                let (at, text) = self.commit().unwrap_or_default();
                let _ = self.key(r, k, false, false, cells);
                return Did::Commit { at, text };
            }
            GridKey::F2 => {
                if let Some(e) = self.editing.as_mut() {
                    e.arrows_move = !e.arrows_move;
                }
                return Did::Nothing;
            }
            GridKey::Up | GridKey::Down | GridKey::PageUp | GridKey::PageDown | GridKey::PageLeft | GridKey::PageRight => return Did::Nothing,
            GridKey::Char(c) if !ctrl => EditKey::Char(c),
            GridKey::All => EditKey::SelectAll,
            GridKey::Backspace => EditKey::Backspace,
            GridKey::Delete => EditKey::Delete,
            GridKey::Left => EditKey::Left,
            GridKey::Right => EditKey::Right,
            GridKey::Home => EditKey::Home,
            GridKey::End => EditKey::End,
            _ => return Did::Nothing,
        };
        let Some(e) = self.editing.as_mut() else { return Did::Nothing };
        let before = e.edit.text.clone();
        edit::key(&mut Plain, &mut e.edit, ek, true, 14.0, f32::MAX / 4.0);
        e.edit.top = 0;
        if e.edit.text != before {
            Did::Typed
        } else {
            Did::Nothing
        }
    }

    // ---- the pointer ----

    /// A press at (x, y) in the grid at `r` (Shift held: the choice runs to it). Typing in a cell
    /// ends first (its words kept: [`Did::Commit`]); a second press soon after on the same cell
    /// types in it with what it holds.
    pub fn press(&mut self, r: Rect, x: i32, y: i32, shift: bool, cells: &dyn Cells) -> Did {
        let part = self.hit(r, x, y);
        let mut did = Did::Nothing;
        if let Some(e) = self.editing.as_ref() {
            // a press in the box typed in stays there
            if part == Part::Cell(e.at) {
                return Did::Nothing;
            }
            if !matches!(part, Part::None) {
                let (at, text) = self.commit().unwrap_or_default();
                did = Did::Commit { at, text };
            }
        }
        let last = self.rows.saturating_sub(1);
        let moved = match part {
            Part::Cell(at) => {
                let now = std::time::Instant::now();
                let again = !shift && self.last_press.is_some_and(|(a, t)| a == at && now.duration_since(t) <= std::time::Duration::from_millis(500));
                self.last_press = Some((at, now));
                self.tab_from = None;
                if shift {
                    self.end = at;
                } else {
                    self.active = at;
                    self.anchor = at;
                    self.end = at;
                }
                self.drag = Some(Drag::Cells);
                self.cover();
                if again && did == Did::Nothing {
                    self.drag = None;
                    let s = cells.source(self.active);
                    self.begin(&s, false);
                    return Did::Began;
                }
                true
            }
            Part::Col(c) => {
                if shift {
                    self.end = At::new(last, c);
                    self.anchor.row = 0;
                } else {
                    self.anchor = At::new(0, c);
                    self.end = At::new(last, c);
                    self.active = At::new(self.top, c);
                }
                self.drag = Some(Drag::Cols);
                true
            }
            Part::Row(rw) => {
                let lastc = self.cols.saturating_sub(1);
                if shift {
                    self.end = At::new(rw, lastc);
                    self.anchor.col = 0;
                } else {
                    self.anchor = At::new(rw, 0);
                    self.end = At::new(rw, lastc);
                    self.active = At::new(rw, self.left);
                }
                self.drag = Some(Drag::Rows);
                true
            }
            Part::Corner => {
                self.anchor = At::new(0, 0);
                self.end = At::new(last, self.cols.saturating_sub(1));
                self.active = At::new(self.top, self.left);
                true
            }
            Part::ColEdge(col) => {
                self.drag = Some(Drag::ColEdge { col, x0: x, w0: self.width(col) });
                false
            }
            Part::RowEdge(row) => {
                self.drag = Some(Drag::RowEdge { row, y0: y, h0: self.height(row) });
                false
            }
            Part::VThumb => {
                self.drag = Some(Drag::VThumb { y0: y, top0: self.top, span: self.v_span(r) });
                false
            }
            Part::Filter(cell) => {
                if did != Did::Nothing {
                    return did;
                }
                return match self.filter_button_at(r, cell) {
                    Some(at) => Did::FilterButton { row: cell.row, col: cell.col, at },
                    None => Did::Nothing,
                };
            }
            Part::List => {
                if did != Did::Nothing {
                    return did;
                }
                return match (self.list_button, self.list_button_rect(r)) {
                    (Some(at), Some(rect)) => Did::ListButton { at, rect },
                    _ => Did::Nothing,
                };
            }
            Part::Fill => {
                // pressed twice: down as far as the column beside goes, as a spreadsheet's double
                // click on the handle; taken by the program as a drag let go ([`Grid::take_fill`])
                let now = std::time::Instant::now();
                let again = self.last_fill_press.is_some_and(|t| now.duration_since(t) <= std::time::Duration::from_millis(500));
                self.last_fill_press = (!again).then_some(now);
                if again {
                    self.drag = None;
                    self.fill = None;
                    let (a, b) = self.selection();
                    if let Some(end) = self.fill_down_end(a, b, cells) {
                        self.filled = Some(((a, b), (a, At::new(end, b.col))));
                    }
                    return did;
                }
                self.drag = Some(Drag::Fill);
                self.fill = Some(self.selection());
                false
            }
            Part::HThumb => {
                self.drag = Some(Drag::HThumb { x0: x, left0: self.left, span: self.h_span(r) });
                false
            }
            Part::VTrack(down) => {
                let n = self.page_rows(r);
                self.top = if down { self.top.saturating_add(n).min(last) } else { self.top.saturating_sub(n).max(self.frozen.row) };
                return if did == Did::Nothing { Did::Scrolled } else { did };
            }
            Part::HTrack(right) => {
                let n = self.page_cols(r);
                self.left = if right { self.left.saturating_add(n).min(self.cols.saturating_sub(1)) } else { self.left.saturating_sub(n).max(self.frozen.col) };
                return if did == Did::Nothing { Did::Scrolled } else { did };
            }
            Part::None => false,
        };
        match did {
            Did::Nothing if moved => Did::Moved,
            d => d,
        }
    }

    /// The pointer moved to (x, y) with the button held: the choice runs to it (scrolling a row or
    /// a column when past the edge), an edge sizes its column or row, a thumb scrolls.
    pub fn drag_to(&mut self, r: Rect, x: i32, y: i32) -> Did {
        let Some(d) = self.drag else { return Did::Nothing };
        let c = self.cells_rect(r);
        match d {
            Drag::Cells | Drag::Cols | Drag::Rows => {
                // past an edge: the view moves on by one
                if y >= c.bottom() && d != Drag::Cols {
                    self.top = self.top.saturating_add(1).min(self.rows.saturating_sub(1));
                } else if y < c.y && d != Drag::Cols && self.top > self.frozen.row {
                    self.top -= 1;
                }
                if x >= c.right() && d != Drag::Rows {
                    self.left = self.left.saturating_add(1).min(self.cols.saturating_sub(1));
                } else if x < c.x && d != Drag::Rows && self.left > self.frozen.col {
                    self.left -= 1;
                }
                let at = self.nearest(r, x, y);
                let end = match d {
                    Drag::Cols => At::new(self.end.row, at.col),
                    Drag::Rows => At::new(at.row, self.end.col),
                    _ => at,
                };
                if end == self.end {
                    return Did::Nothing;
                }
                self.end = end;
                self.cover();
                Did::Moved
            }
            Drag::ColEdge { col, x0, w0 } => {
                self.set_width(col, self.unzoomed(w0.saturating_add(x - x0)));
                Did::Sized
            }
            Drag::RowEdge { row, y0, h0 } => {
                self.set_height(row, self.unzoomed(h0.saturating_add(y - y0)));
                Did::Sized
            }
            Drag::Fill => {
                // past an edge the view moves on by one, as a choice's drag
                if y >= c.bottom() {
                    self.top = self.top.saturating_add(1).min(self.rows.saturating_sub(1));
                } else if y < c.y && self.top > self.frozen.row {
                    self.top -= 1;
                }
                if x >= c.right() {
                    self.left = self.left.saturating_add(1).min(self.cols.saturating_sub(1));
                } else if x < c.x && self.left > self.frozen.col {
                    self.left -= 1;
                }
                let at = self.nearest(r, x, y);
                let (a, b) = self.selection();
                let to = fill_target(a, b, at);
                if self.fill == Some(to) {
                    return Did::Nothing;
                }
                self.fill = Some(to);
                Did::Moved
            }
            Drag::VThumb { y0, top0, span } => {
                let track = self.vbar(r);
                let view = self.page_rows(r);
                let t = Grid::thumb(track, true, top0, span, view);
                let room = i64::from((track.h - t.h).max(1));
                let moved = i64::from(span.saturating_sub(view));
                let to = i64::from(top0) + i64::from(y - y0) * moved / room;
                self.top = to.clamp(0, moved.max(i64::from(top0)).min(i64::from(self.rows.saturating_sub(1)))).max(i64::from(self.frozen.row)) as u32;
                Did::Scrolled
            }
            Drag::HThumb { x0, left0, span } => {
                let track = self.hbar(r);
                let view = self.page_cols(r);
                let t = Grid::thumb(track, false, left0, span, view);
                let room = i64::from((track.w - t.w).max(1));
                let moved = i64::from(span.saturating_sub(view));
                let to = i64::from(left0) + i64::from(x - x0) * moved / room;
                self.left = to.clamp(0, moved.max(i64::from(left0)).min(i64::from(self.cols.saturating_sub(1)))).max(i64::from(self.frozen.col)) as u32;
                Did::Scrolled
            }
        }
    }

    /// The button let go: whatever was held is let go. True when something was.
    pub fn release(&mut self) -> bool {
        if self.drag == Some(Drag::Fill) {
            if let Some(to) = self.fill.take() {
                let from = self.selection();
                if to != from {
                    self.filled = Some((from, to));
                }
            }
        }
        self.drag.take().is_some()
    }
}

/// The cells a fill dragged from the choice `a`..`b` to cell `at` reaches: the choice grown down,
/// up, right or left (the way the pointer went furthest), or shrunk to the rows (else the columns)
/// up to `at` when it is inside (the rest to be cleared, as a spreadsheet does).
pub fn fill_target(a: At, b: At, at: At) -> (At, At) {
    let (r, c) = (i64::from(at.row), i64::from(at.col));
    let down = r - i64::from(b.row);
    let up = i64::from(a.row) - r;
    let right = c - i64::from(b.col);
    let left = i64::from(a.col) - c;
    let (vert, horiz) = (down.max(up), right.max(left));
    if vert <= 0 && horiz <= 0 {
        return if at.row < b.row {
            (a, At::new(at.row.max(a.row), b.col))
        } else if at.col < b.col {
            (a, At::new(b.row, at.col.max(a.col)))
        } else {
            (a, b)
        };
    }
    if vert >= horiz {
        if down > 0 {
            (a, At::new(at.row, b.col))
        } else {
            (At::new(at.row, a.col), b)
        }
    } else if right > 0 {
        (a, At::new(b.row, at.col))
    } else {
        (At::new(a.row, at.col), b)
    }
}

/// The pointer's shape over a part: a column's edge ↔, a row's ↕, a thick cross over the cells.
pub fn cursor(part: Part) -> crate::Cursor {
    match part {
        Part::ColEdge(_) => crate::Cursor::ColResize,
        Part::RowEdge(_) => crate::Cursor::RowResize,
        Part::Cell(_) => crate::Cursor::Cell,
        Part::Fill => crate::Cursor::Crosshair,
        _ => crate::Cursor::Default,
    }
}

fn solid(c: Rgb) -> u32 {
    rgba(c.0, c.1, c.2, 255)
}

/// The headings' colours in theme `t`: their fill, their words, their lines.
fn heads(t: &Theme) -> (u32, Rgb, u32) {
    if t.glass {
        (crate::look::deep(255), t.dim, crate::look::rim(40))
    } else {
        (solid(t.frame), t.dim, t.lit(60))
    }
}

/// Words in the middle of `r`.
fn centred(p: &mut dyn Painter, r: Rect, s: &str, size: f32, color: Rgb, bold: bool) {
    let w = p.width(s, size, bold);
    let x = r.x + ((r.w as f32 - w) / 2.0).round() as i32;
    p.text(s, size, x, baseline(r, size), color, bold);
}

/// Where words of `size` stand in a row `r`: a little above its foot, as a sheet's cells keep
/// their words at the bottom (Thai's marks below the line still inside).
fn baseline(r: Rect, size: f32) -> i32 {
    r.y + ((r.h as f32 + size * 0.72) / 2.0).round() as i32
}

/// The form's layer of the grid at `r`: the paper, the gridlines, the headings (those of the cells
/// chosen lit), the corner and the scroll bars. The cells' words are the program's to draw
/// ([`draw_cells`]); what is chosen lies over them ([`draw_over`]).
pub fn draw(p: &mut dyn Painter, r: Rect, g: &Grid, t: &Theme) {
    let c = g.cells_rect(r);
    let (head_fill, head_ink, head_line) = heads(t);
    p.fill(r, head_fill);
    p.fill(c, solid(PAPER));
    let cols = g.cols_in_view(r);
    let rows = g.rows_in_view(r);
    let (first, last) = g.selection();
    let a = t.accent;
    let lit_fill = rgba(a.0, a.1, a.2, if t.glass { 70 } else { 45 });
    let size = head_size() * g.scale();
    // the rows of a filtered range: their numbers blue, as a spreadsheet shows them
    let filtered: Vec<(u32, u32)> = g.filter.iter().chain(g.filters.iter()).filter(|f| !f.on.is_empty()).map(|f| (f.row + 1, f.end)).collect();
    // the gridlines: one line a column and a row, not a box a cell
    if g.gridlines {
        let line = solid(GRIDLINE);
        for (_, x, w) in &cols {
            let lx = x + w - 1;
            if lx < c.right() {
                p.fill(Rect::new(lx, c.y, 1, c.h), line);
            }
        }
        for (_, y, h) in &rows {
            let ly = y + h - 1;
            if ly < c.bottom() {
                p.fill(Rect::new(c.x, ly, c.w, 1), line);
            }
        }
    }
    // the frozen panes' edges: a darker line under the last frozen row and right of the last column
    let edge = rgba(110, 116, 124, 255);
    if g.frozen.row > 0 {
        if let Some((_, y, h)) = rows.iter().find(|(i, _, _)| *i + 1 == g.frozen.row) {
            p.fill(Rect::new(r.x, y + h - 1, r.w - BAR, 1), edge);
        }
    }
    if g.frozen.col > 0 {
        if let Some((_, x, w)) = cols.iter().find(|(i, _, _)| *i + 1 == g.frozen.col) {
            p.fill(Rect::new(x + w - 1, r.y, 1, r.h - BAR), edge);
        }
    }
    // the column letters
    p.clip(Some(Rect::new(c.x, r.y, c.w, c.y - r.y)));
    for (i, x, w) in &cols {
        let hr = Rect::new(*x, r.y, *w, c.y - r.y);
        let lit = (first.col..=last.col).contains(i);
        if lit {
            p.fill(hr, lit_fill);
            p.fill(Rect::new(hr.x, hr.bottom() - 2, hr.w, 2), solid(a));
        }
        p.fill(Rect::new(hr.right() - 1, hr.y + 3, 1, hr.h - 6), head_line);
        if *w >= 8 {
            centred(p, hr, &col_name(*i), size, if lit { if t.glass { t.text } else { a } } else { head_ink }, lit);
        }
    }
    // the row numbers
    p.clip(Some(Rect::new(r.x, c.y, c.x - r.x, c.h)));
    for (i, y, h) in &rows {
        let hr = Rect::new(r.x, *y, c.x - r.x, *h);
        let lit = (first.row..=last.row).contains(i);
        if lit {
            p.fill(hr, lit_fill);
            p.fill(Rect::new(hr.right() - 2, hr.y, 2, hr.h), solid(a));
        }
        p.fill(Rect::new(hr.x + 3, hr.bottom() - 1, hr.w - 6, 1), head_line);
        if *h >= 8 {
            let blue = filtered.iter().any(|&(f0, f1)| (f0..=f1).contains(i));
            let ink = if lit { if t.glass { t.text } else { a } } else if blue { (0, 102, 204) } else { head_ink };
            centred(p, hr, &(u64::from(*i) + 1).to_string(), size, ink, lit);
        }
    }
    p.clip(None);
    // the corner: a small triangle pointing at the cells (the whole sheet)
    let corner = Rect::new(r.x, r.y, c.x - r.x, c.y - r.y);
    for k in 0..7 {
        p.fill(Rect::new(corner.right() - 4 - k, corner.bottom() - 4 - (6 - k), k + 1, 1), rgba(head_ink.0, head_ink.1, head_ink.2, 120));
    }
    p.fill(Rect::new(c.x - 1, r.y, 1, r.h - BAR), head_line);
    p.fill(Rect::new(r.x, c.y - 1, r.w - BAR, 1), head_line);
    // the scroll bars: a quiet track, a rounded thumb
    let (thumb, track) = if t.glass { (crate::look::rim(70), rgba(0, 0, 0, 60)) } else { (t.lit(110), solid(t.frame)) };
    for (bar, th) in [(g.vbar(r), g.vthumb(r)), (g.hbar(r), g.hthumb(r))] {
        p.fill(bar, track);
        if th.w > 0 && th.h > 0 {
            p.round(th, (th.w.min(th.h) as f32 / 2.0).min(4.0), &mut |_, _, _| thumb);
        }
    }
    p.fill(Rect::new(r.right() - BAR, r.bottom() - BAR, BAR, BAR), track);
}

/// The cells' fills, words and borders in view, asked of the program's `cells` one by one (only
/// those in view): numbers at the right (`#` across a cell too narrow for them), words at the left
/// running on over the empty cells beside them, stopping at a filled one; wrapped words in lines
/// inside their cell; a merged range as one cell with its first cell's look. Drawn by the program
/// in its own `paint`, over the form's layer ([`draw`]).
pub fn draw_cells(p: &mut dyn Painter, r: Rect, g: &Grid, cells: &dyn Cells, t: &Theme) {
    let _ = t;
    // the zoom: each cell's words drawn bigger or smaller (the program's sizes are at 100 per cent)
    let z = g.scale();
    let zoom = |s: Option<Shown>| -> Option<Shown> {
        s.map(|mut s| {
            if z != 1.0 {
                s.size = Some(s.size.unwrap_or_else(cell_size) * z);
            }
            s
        })
    };
    let area = g.cells_rect(r);
    let cols = g.cols_in_view(r);
    let rows = g.rows_in_view(r);
    p.clip(Some(area));
    // the merged ranges that show: each with its rectangle (some of it may be out of view)
    let in_view = |a: At, b: At| rows.iter().any(|(i, _, _)| (a.row..=b.row).contains(i)) && cols.iter().any(|(i, _, _)| (a.col..=b.col).contains(i));
    let merges: Vec<(At, At, Rect)> = g.merges.iter().filter(|(a, b)| in_view(*a, *b)).filter_map(|&(a, b)| merge_rect(r, g, a, b).map(|m| (a, b, m))).collect();
    let merged = |row: u32, col: u32| merges.iter().position(|(a, b, _)| (a.row..=b.row).contains(&row) && (a.col..=b.col).contains(&col));
    let mut borders: Vec<(Rect, Lines)> = Vec::new();
    let mut line: Vec<Option<Shown>> = Vec::with_capacity(cols.len());
    for &(row, y, h) in &rows {
        line.clear();
        line.extend(cols.iter().map(|&(col, _, _)| if merged(row, col).is_some() { None } else { zoom(cells.shown(At::new(row, col))) }));
        let in_merge: Vec<bool> = cols.iter().map(|&(col, _, _)| merged(row, col).is_some()).collect();
        // a merged cell is never empty: words do not run into it
        let empty = |i: usize, line: &[Option<Shown>]| !in_merge[i] && line[i].as_ref().is_none_or(|s| s.text.is_empty());
        // the fills first, a gridline's room kept at the right and the foot
        for (i, s) in line.iter().enumerate() {
            if let Some(f) = s.as_ref().and_then(|s| s.fill) {
                let (_, x, w) = cols[i];
                p.fill(Rect::new(x, y, (w - 1).max(0), (h - 1).max(0)), solid(f));
            }
            if let Some(b) = s.as_ref().and_then(|s| s.bar.as_ref()) {
                let (_, x, w) = cols[i];
                marks::draw_bar(p, Rect::new(x, y, w, h), b);
            }
            if let Some(ic) = s.as_ref().and_then(|s| s.icon.as_ref()) {
                let (_, x, w) = cols[i];
                if let Some(sq) = icon_rect(Rect::new(x, y, w, h), z) {
                    marks::draw_icon(p, sq, ic);
                }
            }
            if let Some(s) = s.as_ref().filter(|s| !s.border.is_none()) {
                let (_, x, w) = cols[i];
                borders.push((Rect::new(x, y, w, h), s.border));
            }
        }
        for i in 0..line.len() {
            let Some(s) = line[i].as_ref().filter(|s| !s.text.is_empty()) else { continue };
            let (_, x, w) = cols[i];
            let cell = Rect::new(x, y, w, h);
            if s.wrap && !s.number {
                words_in(p, cell, cell, area, s, z);
                continue;
            }
            let size = s.size.unwrap_or_else(cell_size);
            let tw = width_of(p, s, &s.text, size).ceil() as i32;
            if s.number && tw + 6 > w {
                // too narrow for the number: #s across the cell, never a part of it
                let hw = p.width("#", size, false).max(1.0);
                let n = (((w - 4) as f32) / hw).floor().max(0.0) as usize;
                if n > 0 {
                    let hashes = "#".repeat(n.min(256));
                    let hx = x + w - 3 - (hw * n as f32).round() as i32;
                    p.clip(rect_and(cell, area));
                    p.text(&hashes, size, hx, base_of(cell, s, size, z), s.color.unwrap_or(INK), false);
                    p.clip(Some(area));
                }
                continue;
            }
            // how far the words may run: over empty cells beside, as far as they need
            let (mut a, mut b) = (i, i);
            let mut room = w - 6 - (f32::from(s.indent) * INDENT as f32 * z) as i32 - if s.icon.is_some() { icon_room(z) } else { 0 };
            match s.align {
                Align::Left => {
                    while room < tw && b + 1 < line.len() && empty(b + 1, &line) {
                        b += 1;
                        room += cols[b].2;
                    }
                }
                Align::Right => {
                    while room < tw && a > 0 && empty(a - 1, &line) {
                        a -= 1;
                        room += cols[a].2;
                    }
                }
                Align::Center => {
                    while room < tw && ((b + 1 < line.len() && empty(b + 1, &line)) || (a > 0 && empty(a - 1, &line))) {
                        if b + 1 < line.len() && empty(b + 1, &line) {
                            b += 1;
                            room += cols[b].2;
                        }
                        if room < tw && a > 0 && empty(a - 1, &line) {
                            a -= 1;
                            room += cols[a].2;
                        }
                    }
                }
            }
            let span = Rect::new(cols[a].1, y, cols[b].1 + cols[b].2 - cols[a].1, h);
            if a != i || b != i {
                // the gridlines under the words that run over are hidden, as a sheet hides them
                p.fill(Rect::new(span.x, y, span.w - 1, (h - 1).max(0)), solid(s.fill.unwrap_or(PAPER)));
            }
            words_in(p, cell, span, area, s, z);
        }
    }
    // the merged ranges: one fill over the cells' gridlines, their first cell's words and borders
    for (a, b, m) in &merges {
        let s = zoom(cells.shown(*a)).unwrap_or_default();
        p.fill(Rect::new(m.x, m.y, (m.w - 1).max(0), (m.h - 1).max(0)), solid(s.fill.unwrap_or(PAPER)));
        if !s.text.is_empty() {
            words_in(p, *m, *m, area, &s, z);
        }
        // the range's outer edges take the borders of the cells along them: its first cell's left
        // and top, the top right cell's right, the bottom left cell's bottom
        let mut lines = Lines { left: s.border.left, top: s.border.top, ..Lines::default() };
        lines.right = if b.col == a.col { s.border.right } else { cells.shown(At::new(a.row, b.col)).and_then(|x| x.border.right) };
        lines.bottom = if b.row == a.row { s.border.bottom } else { cells.shown(At::new(b.row, a.col)).and_then(|x| x.border.bottom) };
        if !lines.is_none() {
            borders.push((*m, lines));
        }
    }
    for (cell, lines) in &borders {
        draw_lines(p, *cell, lines);
    }
    p.clip(None);
}

/// One step of indent in pixels.
const INDENT: i32 = 10;

/// How wide `text` is in `s`'s face, size and weight.
fn width_of(p: &mut dyn Painter, s: &Shown, text: &str, size: f32) -> f32 {
    match &s.face {
        Some(face) => p.width_face(face, text, size, s.bold),
        None => p.width(text, size, s.bold),
    }
}

/// The baseline of one line of words of `size` in `cell`, as `s` sits up and down: at the bottom
/// (a sheet's own way), in the middle, at the top.
fn base_of(cell: Rect, s: &Shown, size: f32, z: f32) -> i32 {
    match s.valign {
        VAlign::Bottom => cell.y + cell.h - ((ROW_H as f32 * z - size * 1.05) / 2.0).max(3.0 * z.min(1.0)).round() as i32,
        VAlign::Center => cell.y + ((cell.h as f32 + size * 0.72) / 2.0).round() as i32,
        VAlign::Top => cell.y + 3 + (size * 0.95).round() as i32,
    }
}

/// `s`'s words in `cell` (their place across it from `s`'s alignment and indent), allowed to show
/// in `span` (the cell, or the cell and the empty ones its words run over), cut to `area`; wrapped
/// in lines when `s` wraps. Underline and strike drawn as lines under and through the words.
fn words_in(p: &mut dyn Painter, cell: Rect, span: Rect, area: Rect, s: &Shown, z: f32) {
    let size = s.size.unwrap_or_else(cell_size);
    let ink = s.color.unwrap_or(INK);
    // an icon at the cell's left: the words begin after it
    let indent = (f32::from(s.indent) * INDENT as f32 * z) as i32 + if s.icon.is_some() && s.align != Align::Right { icon_room(z) } else { 0 };
    p.clip(rect_and(span, area));
    let lines: Vec<(usize, usize)> = if s.wrap && !s.number { edit::wrap(p, &s.text, size, ((cell.w - 6 - indent).max(8)) as f32) } else { vec![(0, s.text.len())] };
    let step = (size * 1.3).round() as i32;
    let n = lines.len() as i32;
    // the first line's baseline: the block of lines sits as one line would
    let first = match s.valign {
        VAlign::Top => base_of(cell, s, size, z),
        VAlign::Center => base_of(cell, s, size, z) - (n - 1) * step / 2,
        VAlign::Bottom => base_of(cell, s, size, z) - (n - 1) * step,
    };
    for (k, (a, b)) in lines.iter().enumerate() {
        let text = s.text[*a..*b].trim_end_matches(['\n', '\r']);
        if text.is_empty() {
            continue;
        }
        let base = first + k as i32 * step;
        if base - (size as i32) > cell.bottom() || base < cell.y {
            continue;
        }
        let tw = width_of(p, s, text, size).ceil() as i32;
        let tx = match s.align {
            Align::Left => cell.x + 3 + indent,
            Align::Right => cell.right() - 4 - tw - indent,
            Align::Center => cell.x + (cell.w - tw) / 2,
        };
        let tx = tx.max(span.x + 2).min((span.right() - 4 - tw).max(span.x + 2));
        p.text_styled(s.face.as_deref(), text, size, tx, base, ink, s.bold, s.italic);
        let thick = ((size / 14.0).round() as i32).max(1);
        if s.underline {
            p.fill(Rect::new(tx, base + 2, tw, thick), solid(ink));
        }
        if s.strike {
            p.fill(Rect::new(tx, base - (size * 0.3).round() as i32, tw, thick), solid(ink));
        }
    }
    p.clip(Some(area));
}

/// A cell's border lines on its edges: the left and top on the gridlines before it, the right and
/// bottom on its own; a thick line centred on the gridline, a double one as two thin lines.
fn draw_lines(p: &mut dyn Painter, c: Rect, l: &Lines) {
    let side = |p: &mut dyn Painter, line: &Line, at: i32, vertical: bool| {
        let paint = |p: &mut dyn Painter, off: i32, wt: i32| {
            let (from, to) = if vertical { (c.y - 1, c.bottom()) } else { (c.x - 1, c.right()) };
            for (a, n) in dash_pieces(from, to, line.dash) {
                let r = if vertical { Rect::new(at + off, a, wt, n) } else { Rect::new(a, at + off, n, wt) };
                p.fill(r, solid(line.color));
            }
        };
        if line.double {
            paint(p, -1, 1);
            paint(p, 1, 1);
        } else {
            let wt = i32::from(line.weight.clamp(1, 3));
            paint(p, -(wt - 1) / 2, wt);
        }
    };
    if let Some(line) = &l.left {
        side(p, line, c.x - 1, true);
    }
    if let Some(line) = &l.right {
        side(p, line, c.right() - 1, true);
    }
    if let Some(line) = &l.top {
        side(p, line, c.y - 1, false);
    }
    if let Some(line) = &l.bottom {
        side(p, line, c.bottom() - 1, false);
    }
}

/// The screen's rectangle of the merged range `a`..`b` whole, from its rows' and columns' sizes:
/// its first row and column may be above or left of the view (scrolled away or frozen), its last
/// below or right of it. None when no row or no column of it is in view.
pub fn merge_rect(r: Rect, g: &Grid, a: At, b: At) -> Option<Rect> {
    let cols = g.cols_in_view(r);
    let rows = g.rows_in_view(r);
    let c0 = cols.iter().find(|(c, _, _)| (a.col..=b.col).contains(c))?;
    let r0 = rows.iter().find(|(rw, _, _)| (a.row..=b.row).contains(rw))?;
    // what lies before the first one in view, and the whole size of the range
    let before_x = g.span_px(a.col, c0.0, false);
    let before_y = g.span_px(a.row, r0.0, true);
    let w = g.span_px(a.col, b.col.saturating_add(1), false);
    let h = g.span_px(a.row, b.row.saturating_add(1), true);
    Some(Rect::new(c0.1 - before_x, r0.1 - before_y, w.min(1 << 24), h.min(1 << 24)))
}

impl Grid {
    /// The pixels of rows (or columns) `from` up to `to` (not included): the usual size each, the
    /// ones that differ looked up (never each one of a million).
    pub fn span_px(&self, from: u32, to: u32, rows: bool) -> i32 {
        if to <= from {
            return 0;
        }
        let (sizes, usual) = if rows { (&self.heights, self.row_h) } else { (&self.widths, self.col_w) };
        let usual = self.zoomed(usual);
        let mut total = i64::from(to - from) * i64::from(usual);
        for (_, v) in sizes.range(from..to) {
            total += i64::from(self.zoomed(*v)) - i64::from(usual);
        }
        total.clamp(0, i64::from(i32::MAX / 4)) as i32
    }
}

/// Where two rectangles overlap, if they do.
fn rect_and(a: Rect, b: Rect) -> Option<Rect> {
    crate::document::overlap(a, b)
}

/// The screen's rectangle of cells `first` to `last` cut to the view, if any of them shows.
pub fn span_rect(r: Rect, g: &Grid, first: At, last: At) -> Option<Rect> {
    let cols = g.cols_in_view(r);
    let rows = g.rows_in_view(r);
    let c0 = cols.iter().find(|(c, _, _)| *c >= first.col && *c <= last.col)?;
    let c1 = cols.iter().rev().find(|(c, _, _)| *c >= first.col && *c <= last.col)?;
    let r0 = rows.iter().find(|(rw, _, _)| *rw >= first.row && *rw <= last.row)?;
    let r1 = rows.iter().rev().find(|(rw, _, _)| *rw >= first.row && *rw <= last.row)?;
    // a side beyond the view is drawn a little past it, so its edge does not show
    let x0 = if first.col < c0.0 { c0.1 - 3 } else { c0.1 - 1 };
    let y0 = if first.row < r0.0 { r0.1 - 3 } else { r0.1 - 1 };
    let x1 = if last.col > c1.0 { c1.1 + c1.2 + 3 } else { c1.1 + c1.2 };
    let y1 = if last.row > r1.0 { r1.1 + r1.2 + 3 } else { r1.1 + r1.2 };
    Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// What lies over the cells' words: the cells chosen lit (the active one left white), a ring round
/// them and a small square at their corner, and the box typed in over the active cell with its
/// caret blinking by `phase` while the grid has the keyboard.
pub fn draw_over(p: &mut dyn Painter, r: Rect, g: &Grid, focused: bool, phase: f32, t: &Theme) {
    let area = g.cells_rect(r);
    let a = t.accent;
    p.clip(Some(area));
    let (first, last) = g.selection();
    let ring = solid(a);
    if let Some(s) = span_rect(r, g, first, last) {
        if g.many() {
            let tint = rgba(a.0, a.1, a.2, 38);
            match g.area_rect(r, g.active) {
                Some(ac) => {
                    // round the active cell: above, below, left, right of it
                    let inner = Rect::new(s.x + 1, s.y + 1, s.w - 1, s.h - 1);
                    for part in [
                        Rect::new(inner.x, inner.y, inner.w, ac.y - inner.y),
                        Rect::new(inner.x, ac.bottom(), inner.w, inner.bottom() - ac.bottom()),
                        Rect::new(inner.x, ac.y, ac.x - inner.x, ac.h),
                        Rect::new(ac.right(), ac.y, inner.right() - ac.right(), ac.h),
                    ] {
                        if part.w > 0 && part.h > 0 {
                            p.fill(part, tint);
                        }
                    }
                }
                None => p.fill(Rect::new(s.x + 1, s.y + 1, s.w - 1, s.h - 1), tint),
            }
        }
        // the ring, two pixels, and the corner's small square
        p.fill(Rect::new(s.x, s.y, s.w + 1, 2), ring);
        p.fill(Rect::new(s.x, s.bottom() - 1, s.w + 1, 2), ring);
        p.fill(Rect::new(s.x, s.y, 2, s.h + 1), ring);
        p.fill(Rect::new(s.right() - 1, s.y, 2, s.h + 1), ring);
        if g.editing.is_none() {
            p.fill(Rect::new(s.right() - 3, s.bottom() - 3, 7, 7), solid(PAPER));
            p.fill(Rect::new(s.right() - 2, s.bottom() - 2, 5, 5), ring);
        }
    }
    if let Some(e) = &g.editing {
        if let Some(cr) = g.area_rect(r, e.at) {
            let size = cell_size() * g.scale();
            let text = &e.edit.text;
            let tw = p.width(text, size, false).ceil() as i32;
            // the box grows to the right as the words do, as far as the view
            let w = (tw + 10).max(cr.w).min((area.right() - cr.x).max(cr.w));
            let bx = Rect::new(cr.x, cr.y, w, cr.h);
            p.fill(bx, solid(PAPER));
            let caret = e.edit.caret.min(text.len());
            let cx = p.width(&text[..caret], size, false).round() as i32;
            // words longer than the box: the caret's part shows
            let shift = (cx - (w - 8)).max(0);
            let base = cr.y + cr.h - ((cr.h as f32 - size * 1.05) / 2.0).max(3.0).round() as i32;
            p.clip(rect_and(bx, area));
            if let Some((s0, s1)) = e.edit.selection() {
                let x0 = p.width(&text[..s0], size, false).round() as i32;
                let x1 = p.width(&text[..s1], size, false).round() as i32;
                p.fill(Rect::new(bx.x + 3 + x0 - shift, cr.y + 2, x1 - x0, cr.h - 4), rgba(a.0, a.1, a.2, 70));
            }
            p.text(text, size, bx.x + 3 - shift, base, INK, false);
            if focused && (phase * 2.0).fract() < 0.6 {
                p.fill(Rect::new(bx.x + 3 + cx - shift, cr.y + 3, 1, (cr.h - 6).max(4)), solid(INK));
            }
            p.clip(Some(area));
            p.fill(Rect::new(bx.x - 1, bx.y - 1, bx.w + 2, 2), ring);
            p.fill(Rect::new(bx.x - 1, bx.bottom() - 1, bx.w + 2, 2), ring);
            p.fill(Rect::new(bx.x - 1, bx.y - 1, 2, bx.h + 2), ring);
            p.fill(Rect::new(bx.right() - 1, bx.y - 1, 2, bx.h + 2), ring);
        }
    }
    // the cells a fill handle being dragged reaches: a dashed grey outline
    if let Some((fa, fb)) = g.fill.filter(|_| g.drag == Some(Drag::Fill)) {
        if let Some(s) = span_rect(r, g, fa, fb) {
            dashed(p, s, rgba(90, 96, 104, 255));
        }
    }
    if let Some((ca, cb)) = g.copied {
        if let Some(s) = span_rect(r, g, ca, cb) {
            marching(p, s, solid(a), phase);
        }
    }
    draw_filter_buttons(p, r, g, t);
    marks::draw_marks(p, r, g, t);
    p.clip(None);
}

/// The frame of cells copied: dashes of the accent on white, two pixels, moved along by `phase`
/// (seconds) so that they march as the window is drawn again. Only the frame's sides are walked,
/// a dash at a time, and `s` is already cut to the view (a whole column copied is the view's height).
fn marching(p: &mut dyn Painter, s: Rect, ink: u32, phase: f32) {
    let shift = if phase.is_finite() { ((phase * 16.0) as i64).rem_euclid(8) as i32 } else { 0 };
    let white = rgba(255, 255, 255, 255);
    p.fill(Rect::new(s.x, s.y, s.w, 2), white);
    p.fill(Rect::new(s.x, s.bottom() - 1, s.w, 2), white);
    p.fill(Rect::new(s.x, s.y, 2, s.h), white);
    p.fill(Rect::new(s.right() - 1, s.y, 2, s.h), white);
    let mut x = s.x - 8 + shift;
    while x < s.right() {
        let (a, b) = (x.max(s.x), (x + 4).min(s.right()));
        if b > a {
            p.fill(Rect::new(a, s.y, b - a, 2), ink);
            p.fill(Rect::new(a, s.bottom() - 1, b - a, 2), ink);
        }
        x += 8;
    }
    let mut y = s.y - 8 + shift;
    while y < s.bottom() {
        let (a, b) = (y.max(s.y), (y + 4).min(s.bottom()));
        if b > a {
            p.fill(Rect::new(s.x, a, 2, b - a), ink);
            p.fill(Rect::new(s.right() - 1, a, 2, b - a), ink);
        }
        y += 8;
    }
}

/// A dashed outline round `s`, two pixels: four on, three off (only what is in view is drawn).
fn dashed(p: &mut dyn Painter, s: Rect, color: u32) {
    let mut x = s.x;
    while x < s.right() {
        let w = 4.min(s.right() - x);
        p.fill(Rect::new(x, s.y, w, 2), color);
        p.fill(Rect::new(x, s.bottom() - 1, w, 2), color);
        x += 7;
    }
    let mut y = s.y;
    while y < s.bottom() {
        let h = 4.min(s.bottom() - y);
        p.fill(Rect::new(s.x, y, 2, h), color);
        p.fill(Rect::new(s.right() - 1, y, 2, h), color);
        y += 7;
    }
}

/// The filter buttons of the header row's cells in view: a small box with a down arrow; a column
/// with a filter in force has the box in the accent with a funnel, the sorted one a small arrow.
fn draw_filter_buttons(p: &mut dyn Painter, r: Rect, g: &Grid, t: &Theme) {
    if g.filter.is_none() && g.filters.is_empty() {
        return;
    }
    let rows = g.rows_in_view(r);
    let cols = g.cols_in_view(r);
    for f in g.filter.iter().chain(g.filters.iter()) {
        if rows.iter().any(|x| x.0 == f.row) {
            draw_filter_row(p, r, g, f, &cols, t);
        }
    }
}

/// One filter's buttons in its header row, the columns in view (`cols`) only.
fn draw_filter_row(p: &mut dyn Painter, r: Rect, g: &Grid, f: &Filter, cols: &[(u32, i32, i32)], t: &Theme) {
    let a = t.accent;
    for &(col, _, _) in cols.iter().filter(|(c, _, _)| (f.first..=f.last).contains(c)) {
        let Some(b) = g.filter_button_at(r, At::new(f.row, col)) else { continue };
        let on = f.on.contains(&col);
        p.fill(b, rgba(150, 156, 164, 255));
        p.fill(Rect::new(b.x + 1, b.y + 1, b.w - 2, b.h - 2), if on { rgba(a.0, a.1, a.2, 255) } else { rgba(243, 244, 246, 255) });
        let ink = if on { rgba(255, 255, 255, 255) } else { rgba(60, 64, 70, 255) };
        // a down arrow (a funnel's head when filtered), its middle at the box's middle
        let (cx, cy) = (b.x + b.w / 2, b.y + b.h / 2);
        let half = (b.w / 4).clamp(2, 4);
        for k in 0..=half {
            let wide = 2 * (half - k) + 1;
            p.fill(Rect::new(cx - (half - k), cy - half / 2 + k, wide, 1), ink);
        }
        if on {
            // the funnel's stem
            p.fill(Rect::new(cx, cy + half / 2 + 1, 1, (half / 2 + 1).max(2)), ink);
        }
        if let Some((sc, up)) = f.sorted {
            if sc == col {
                // a small arrow at the box's left: up or down
                let x = b.x + 2;
                p.fill(Rect::new(x, b.y + 3, 1, b.h - 6), ink);
                let tip = if up { b.y + 3 } else { b.bottom() - 4 };
                p.fill(Rect::new(x - 1, if up { tip + 1 } else { tip - 1 }, 3, 1), ink);
            }
        }
    }
}

/// Whether control `c` is a grid.
fn is_grid(c: &Control) -> bool {
    c.kind == Kind::Panel && c.is("sheet")
}

impl<'a> Form<'a> {
    /// The grid (a panel of class `sheet`) at (x, y), if any, and where it is.
    pub fn grid_box(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Rect)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).rev().find(|(c, r)| is_grid(c) && !live.hidden.contains(c.id) && r.contains(x, y))
    }

    /// Where grid `id` is (an open task pane beside it makes it narrower).
    pub fn grid_rect(&self, area: Rect, live: &Live, id: &str) -> Option<Rect> {
        self.rect_live(area, live, id)
    }

    /// A press in a grid: it takes the keyboard and does what the press asks ([`Grid::press`]).
    pub fn press_grid(&self, area: Rect, live: &mut Live, x: i32, y: i32, shift: bool, cells: &dyn Cells) -> Option<(&'a Control<'a>, Did)> {
        let (c, r) = self.grid_box(area, live, x, y)?;
        live.focus = Some(c.id.to_string());
        let g = live.grids.entry(c.id.to_string()).or_default();
        Some((c, g.press(r, x, y, shift, cells)))
    }

    /// The pointer moved with the button held after a press in a grid ([`Grid::drag_to`]).
    pub fn drag_grid(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Did)> {
        let (c, r) = self.controls.iter().zip(self.layout_live(area, live)).find(|(c, _)| is_grid(c) && live.grids.get(c.id).is_some_and(|g| g.drag.is_some()))?;
        let g = live.grids.get_mut(c.id)?;
        Some((c, g.drag_to(r, x, y)))
    }

    /// The button let go: every grid lets go of what it held. True when one held something.
    pub fn release_grid(&self, live: &mut Live) -> bool {
        live.grids.values_mut().fold(false, |was, g| g.release() | was)
    }

    /// A key for grid `id` ([`Grid::key`]).
    #[allow(clippy::too_many_arguments)]
    pub fn grid_key(&self, area: Rect, live: &mut Live, id: &str, k: GridKey, shift: bool, ctrl: bool, cells: &dyn Cells) -> Did {
        let Some(r) = self.get(id).filter(|c| is_grid(c)).and_then(|_| self.rect_live(area, live, id)) else { return Did::Nothing };
        live.grids.entry(id.to_string()).or_default().key(r, k, shift, ctrl, cells)
    }

    /// The wheel with Ctrl over a grid: it zooms, ten per cent a notch ([`Grid::zoom_by`]). True
    /// when a grid was under the pointer (the program then saves its zoom: `live.grids[id].zoom`).
    pub fn zoom_grid(&self, area: Rect, live: &mut Live, x: i32, y: i32, notches: i32) -> bool {
        let Some((c, r)) = self.grid_box(area, live, x, y) else { return false };
        live.grids.entry(c.id.to_string()).or_default().zoom_by(r, notches);
        true
    }

    /// The part of a grid under (x, y), for the pointer's shape ([`cursor`]).
    pub fn grid_hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Part)> {
        let (c, r) = self.grid_box(area, live, x, y)?;
        let none = Grid::default();
        Some((c, live.grids.get(c.id).unwrap_or(&none).hit(r, x, y)))
    }

    /// The cells' words of every grid shown, from the program's `cells` (its `paint`): only those
    /// in view are asked for.
    pub fn draw_grid_cells(&self, p: &mut dyn Painter, area: Rect, live: &Live, id: &str, cells: &dyn Cells) {
        let Some(r) = self.get(id).filter(|c| is_grid(c) && !live.hidden.contains(c.id)).and_then(|_| self.rect_live(area, live, id)) else { return };
        let none = Grid::default();
        draw_cells(p, r, live.grids.get(id).unwrap_or(&none), cells, &crate::look::theme(live.theme));
    }
}

#[cfg(test)]
mod tests;
