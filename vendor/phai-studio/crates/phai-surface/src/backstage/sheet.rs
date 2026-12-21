//! A page of the program's own in the Backstage, as Word's พิมพ์ page: a column of controls and,
//! beside it, a preview of pages the program draws. The program gives the page ([`Sheet`], kept in
//! [`super::State::sheets`]; its id is a side bar item's), the Backstage lays it out, draws it in
//! the theme's colours and answers clicks, keys and the wheel; the program hears what it must do
//! ([`super::Press`]) and reads the values when it acts ([`Sheet::number`], [`Sheet::chosen`]...).
//!
//! The column's pieces ([`Piece`]), top to bottom (one marked [`Piece::beside`] stands to the
//! right of the one before it, as Word's สำเนา box beside its big พิมพ์ button):
//! - a heading with a line after it, a line of quiet words;
//! - a big button with an icon over its words ([`super::Press::Pressed`]);
//! - a number box with up and down arrows and its label (typing and the arrows:
//!   [`super::Press::Changed`]);
//! - a line to type in, with its label and words shown while it is empty;
//! - a pick: a row of Studio's colour icon and two lines (what is chosen and a short word about it,
//!   a printer's name and Ready / Offline) that opens a menu of the same rows
//!   ([`crate::MenuItem::detail`]); a row chosen comes to the program's `menu(id)` as `<pick>=<n>`,
//!   where [`crate::Form::backstage_choose`] keeps it;
//! - a link (a word in the accent: [`super::Press::Pressed`]).
//!
//! The preview ([`Preview`]): the page shown on a grey ground, as large as fits or at a zoom; under
//! it ◀ [n] จาก N ▶ (the box typed in), and at the bottom right a zoom slider (10% to 500%, 100% in
//! the middle, a click or a drag), − and +, and a button back to the whole page. The wheel goes
//! from page to page (a page larger than the view is scrolled through first). What is on the page
//! the program draws: phai-app's `Program::paint_part(painter, id, paper)` with the paper's place
//! on the screen ([`crate::draw_over_with`]), so the page is the program's own drawing.
//!
//! What if: a window too narrow puts the preview away (the column takes the page); too short, the
//! column scrolls with the wheel; pieces out of view are not placed; a pick with no rows opens
//! nothing; a page box typed wrong goes back to the page shown; no pages: the preview says so; a
//! zoom far out of range is kept within 10% and 500%; thousands of pages cost what one does (only
//! the page shown is laid out and drawn).

use super::{base, small, u, words, Part, Placed, Press};
use crate::dialogparts::Number;
use crate::{edit, fit, rgba, ribbon, Edit, EditKey, Menu, MenuItem, Painter, Rect, Theme};

/// The preview's zoom: from 10% to 500% (a page's pixel at 1.0 is a screen's pixel).
pub const ZOOM_MIN: f32 = 0.1;
pub const ZOOM_MAX: f32 = 5.0;
/// A step of − and + (Word's ten per cent).
const ZOOM_STEP: f32 = 0.1;

/// A row of a pick and of its menu: Studio's colour icon, its words, a second line about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub icon: String,
    pub words: String,
    pub detail: String,
}

impl Choice {
    pub fn new(icon: &str, words: &str, detail: &str) -> Choice {
        Choice { icon: icon.into(), words: words.into(), detail: detail.into() }
    }
}

/// What a piece of the column is.
#[derive(Debug, Clone, PartialEq)]
pub enum PieceKind {
    /// Bold words with a thin line after them (เครื่องพิมพ์, การตั้งค่า).
    Heading(String),
    /// A line of quiet words.
    Words(String),
    /// A big square button: an icon over its words.
    Big { words: String, icon: String },
    /// A number box with up/down arrows, its label before it.
    Number { label: String, n: Number },
    /// A line to type in, its label before it, `hint` shown while it is empty.
    Text { label: String, edit: Edit, hint: String },
    /// A row showing the choice in force that opens a menu of them all.
    Pick { options: Vec<Choice>, chosen: usize },
    /// Words in the accent that do something (คุณสมบัติเครื่องพิมพ์, ตั้งค่าหน้ากระดาษ).
    Link(String),
}

/// One piece of a [`Sheet`]'s column.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub id: String,
    pub kind: PieceKind,
    /// Stands to the right of the piece before it, in the same row.
    pub beside: bool,
    /// Shown dim; nothing happens when it is clicked.
    pub off: bool,
    /// A words piece's bold line over its words ([`Piece::titled`]); empty: none.
    pub title: String,
}

impl Piece {
    fn new(id: &str, kind: PieceKind) -> Piece {
        Piece { id: id.into(), kind, beside: false, off: false, title: String::new() }
    }
    pub fn heading(words: &str) -> Piece {
        Piece::new("", PieceKind::Heading(words.into()))
    }
    pub fn words(words: &str) -> Piece {
        Piece::new("", PieceKind::Words(words.into()))
    }
    pub fn big(id: &str, words: &str, icon: &str) -> Piece {
        Piece::new(id, PieceKind::Big { words: words.into(), icon: icon.into() })
    }
    /// A whole number from `min` to `max` (สำเนา 1 to 999).
    pub fn number(id: &str, label: &str, value: f64, min: f64, max: f64) -> Piece {
        let mut n = Number { edit: Edit::new(""), step: 1.0, min, max, unit: String::new(), digits: 0 };
        n.set(value);
        Piece::new(id, PieceKind::Number { label: label.into(), n })
    }
    pub fn text(id: &str, label: &str, value: &str, hint: &str) -> Piece {
        Piece::new(id, PieceKind::Text { label: label.into(), edit: Edit::new(value), hint: hint.into() })
    }
    pub fn pick(id: &str, options: Vec<Choice>, chosen: usize) -> Piece {
        let chosen = chosen.min(options.len().saturating_sub(1));
        Piece::new(id, PieceKind::Pick { options, chosen })
    }
    pub fn link(id: &str, words: &str) -> Piece {
        Piece::new(id, PieceKind::Link(words.into()))
    }
    /// An id for a heading or a words line, so the program changes its words ([`Sheet::set_text`]).
    pub fn named(mut self, id: &str) -> Piece {
        self.id = id.into();
        self
    }
    /// A bold line over a words piece's lines (Word's ข้อมูล: ป้องกันเอกสาร over what it does, beside its big button).
    pub fn titled(mut self, title: &str) -> Piece {
        self.title = title.into();
        self
    }
    /// In the same row as the piece before it, to its right.
    pub fn beside(mut self) -> Piece {
        self.beside = true;
        self
    }
    pub fn off(mut self, off: bool) -> Piece {
        self.off = off;
        self
    }
}

/// The pages the program shows beside the column, one at a time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Preview {
    /// What `Program::paint_part` is told to draw.
    pub id: String,
    /// Each page's size, in the program's page pixels (1/96 inch: at a zoom of 1.0 a page's pixel
    /// is a screen pixel, so 100% is the page at its size).
    pub sizes: Vec<(f32, f32)>,
    /// The page shown, from 0.
    pub page: usize,
    /// None: the whole page in view; else the zoom ([`ZOOM_MIN`] to [`ZOOM_MAX`]).
    pub zoom: Option<f32>,
    /// How far down a page larger than the view is scrolled (pixels).
    pub scroll: i32,
    /// The page box under it (the page's number, or what is being typed).
    pub typed: Edit,
}

impl Preview {
    pub fn new(id: &str, sizes: Vec<(f32, f32)>) -> Preview {
        let mut p = Preview { id: id.into(), sizes, ..Preview::default() };
        p.show(0);
        p
    }
    pub fn count(&self) -> usize {
        self.sizes.len()
    }
    /// Shows page `i` (kept among the pages), from its top.
    pub fn show(&mut self, i: usize) {
        self.page = i.min(self.count().saturating_sub(1));
        self.scroll = 0;
        self.typed = Edit::new(if self.count() == 0 { String::new() } else { (self.page + 1).to_string() });
    }
    /// New pages (the document laid out again): the page shown kept when it is still there.
    pub fn set_sizes(&mut self, sizes: Vec<(f32, f32)>) {
        self.sizes = sizes;
        let page = self.page;
        self.show(page);
    }
    /// The page box's words read: the page typed (Thai digits too), from 0; None when it is not a
    /// page.
    fn typed_page(&self) -> Option<usize> {
        let n = crate::dialogparts::leading_number(&self.typed.text)?;
        (n >= 1.0 && n.fract() == 0.0 && (n as usize) <= self.count()).then(|| n as usize - 1)
    }
}

/// A page of the program's own in the Backstage ([module docs](self)).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    /// The side bar item it is the page of (`print`).
    pub id: String,
    pub pieces: Vec<Piece>,
    pub preview: Option<Preview>,
    /// The box with the keyboard: a piece's id, or the preview's page box ([`Sheet::PAGE_BOX`]).
    pub focus: Option<String>,
    /// How far the column is scrolled down (pixels), when it is taller than the window.
    pub top: i32,
    /// The zoom slider's thumb is being dragged.
    pub sliding: bool,
}

impl Sheet {
    /// The focus of the preview's page box.
    pub const PAGE_BOX: &'static str = "^page";

    pub fn new(id: &str) -> Sheet {
        Sheet { id: id.into(), ..Sheet::default() }
    }
    pub fn piece(mut self, p: Piece) -> Sheet {
        self.pieces.push(p);
        self
    }
    pub fn with_preview(mut self, p: Preview) -> Sheet {
        self.preview = Some(p);
        self
    }
    pub fn get(&self, id: &str) -> Option<&Piece> {
        self.pieces.iter().find(|p| !id.is_empty() && p.id == id)
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut Piece> {
        self.pieces.iter_mut().find(|p| !id.is_empty() && p.id == id)
    }
    /// A number box's value (None: empty or not a number), kept within its bounds.
    pub fn number(&self, id: &str) -> Option<f64> {
        match &self.get(id)?.kind {
            PieceKind::Number { n, .. } => n.value().map(|v| v.clamp(n.min, n.max)),
            _ => None,
        }
    }
    /// What is typed in a line.
    pub fn text_of(&self, id: &str) -> Option<String> {
        match &self.get(id)?.kind {
            PieceKind::Text { edit, .. } => Some(edit.text.clone()),
            _ => None,
        }
    }
    /// Sets what a line or a number box shows, or the words of a heading, a words line, a big button or a link.
    pub fn set_text(&mut self, id: &str, words: &str) {
        match self.get_mut(id).map(|p| &mut p.kind) {
            Some(PieceKind::Text { edit, .. }) => *edit = Edit::new(words),
            Some(PieceKind::Number { n, .. }) => n.edit = Edit::new(words),
            Some(PieceKind::Heading(w) | PieceKind::Words(w) | PieceKind::Link(w)) => *w = words.into(),
            Some(PieceKind::Big { words: w, .. }) => *w = words.into(),
            _ => {}
        }
    }
    /// A pick's choice in force.
    pub fn chosen(&self, id: &str) -> Option<usize> {
        match &self.get(id)?.kind {
            PieceKind::Pick { chosen, .. } => Some(*chosen),
            _ => None,
        }
    }
    /// A piece dimmed (nothing happens when it is clicked) or not.
    pub fn set_off(&mut self, id: &str, off: bool) {
        if let Some(p) = self.get_mut(id) {
            p.off = off;
        }
    }
    pub fn set_chosen(&mut self, id: &str, i: usize) {
        if let Some(PieceKind::Pick { options, chosen }) = self.get_mut(id).map(|p| &mut p.kind) {
            *chosen = i.min(options.len().saturating_sub(1));
        }
    }
    /// A pick's rows changed (a printer's status read again), `chosen` in force.
    pub fn set_options(&mut self, id: &str, rows: Vec<Choice>, chosen: usize) {
        if let Some(PieceKind::Pick { options, chosen: c }) = self.get_mut(id).map(|p| &mut p.kind) {
            *c = chosen.min(rows.len().saturating_sub(1));
            *options = rows;
        }
    }
    /// A menu row of a pick chosen (`<pick>=<n>`, as the program's `menu(id)` hears it): kept, and
    /// the pick's id given. None: not one of this page's.
    pub fn choose(&mut self, menu_id: &str) -> Option<String> {
        let (id, n) = menu_id.rsplit_once('=')?;
        let n: usize = n.parse().ok()?;
        match &self.get(id)?.kind {
            PieceKind::Pick { options, .. } if n < options.len() => {}
            _ => return None,
        }
        self.set_chosen(id, n);
        Some(id.to_string())
    }
    /// The menu a pick opens under its row `row`: its rows, the one in force with its dot.
    pub fn menu_for(&self, id: &str, row: Rect) -> Option<Menu> {
        let PieceKind::Pick { options, chosen } = &self.get(id)?.kind else { return None };
        if options.is_empty() {
            return None;
        }
        let items = options.iter().enumerate().map(|(i, c)| MenuItem::new(&format!("{id}={i}"), &c.words).icon(&c.icon).detail(&c.detail).checked(i == *chosen)).collect();
        let mut m = Menu::new(items, row.right(), row.bottom() + 2);
        m.width = row.w.max(200);
        m.above = Some(row.y);
        Some(m)
    }
    /// The keyboard given up: a page typed in the page box shown (else its number put back).
    fn blur(&mut self) {
        if self.focus.as_deref() == Some(Self::PAGE_BOX) {
            if let Some(pv) = self.preview.as_mut() {
                let to = pv.typed_page().unwrap_or(pv.page);
                pv.show(to);
            }
        }
        if let Some(PieceKind::Number { n, .. }) = self.focus.clone().and_then(|f| self.get_mut(&f)).map(|p| &mut p.kind) {
            let v = n.value().unwrap_or(n.min);
            n.set(v);
        }
        self.focus = None;
    }
}

/// Where the page lies in the preview's `view`: its place on the screen, the scale, and how far a
/// page larger than the view may be scrolled. The whole page with room round it when `zoom` is
/// None.
pub fn paper(view: Rect, size: (f32, f32), zoom: Option<f32>, scroll: i32) -> (Rect, f32, i32) {
    let pad = u(16);
    let (w, h) = (size.0.max(1.0), size.1.max(1.0));
    let fit = ((view.w - 2 * pad).max(8) as f32 / w).min((view.h - 2 * pad).max(8) as f32 / h);
    let s = zoom.map(|z| z.clamp(ZOOM_MIN, ZOOM_MAX)).unwrap_or(fit);
    let (pw, ph) = ((w * s).round() as i32, (h * s).round() as i32);
    let x = view.x + (view.w - pw) / 2;
    let most = (ph + 2 * pad - view.h).max(0);
    let y = if most == 0 { view.y + (view.h - ph) / 2 } else { view.y + pad - scroll.clamp(0, most) };
    (Rect::new(x, y, pw, ph), s, most)
}

/// The zoom at `t` along the slider (0 the left end, 1 the right): 10% to 100% in the left half,
/// 100% to 500% in the right, as Word's.
pub fn zoom_at(t: f32) -> f32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.5 };
    if t < 0.5 {
        ZOOM_MIN + (1.0 - ZOOM_MIN) * t / 0.5
    } else {
        1.0 + (ZOOM_MAX - 1.0) * (t - 0.5) / 0.5
    }
}

/// Where zoom `z` is along the slider (0 to 1).
pub fn place_of(z: f32) -> f32 {
    let z = if z.is_finite() { z.clamp(ZOOM_MIN, ZOOM_MAX) } else { 1.0 };
    if z < 1.0 {
        (z - ZOOM_MIN) / (1.0 - ZOOM_MIN) * 0.5
    } else {
        0.5 + (z - 1.0) / (ZOOM_MAX - 1.0) * 0.5
    }
}

/// A piece's height and width in the column `cw` wide (`room`: what is left of the row).
fn size_of(p: &mut dyn Painter, piece: &Piece, room: i32) -> (i32, i32) {
    match &piece.kind {
        PieceKind::Heading(_) => (room, u(30)),
        // its lines (split at a line's end), the title's over them
        PieceKind::Words(w) => (room, u(20) * (w.split('\n').count() as i32 + i32::from(!piece.title.is_empty())) + u(2)),
        PieceKind::Big { .. } => (u(84).min(room), u(84)),
        PieceKind::Number { label, .. } => ((label_w(p, label) + u(80)).min(room), u(30)),
        PieceKind::Text { .. } => (room, u(30)),
        PieceKind::Pick { .. } => (room, u(56)),
        PieceKind::Link(w) => ((p.width(w, words(), false) as i32 + u(8)).min(room), u(24)),
    }
}

/// The room a box's label takes before it (none when it has none).
fn label_w(p: &mut dyn Painter, label: &str) -> i32 {
    if label.is_empty() {
        0
    } else {
        p.width(label, words(), false) as i32 + u(10)
    }
}

/// A number box's or a line's box in its piece's place.
fn field_box(p: &mut dyn Painter, piece: &Piece, r: Rect) -> Rect {
    let (label, w) = match &piece.kind {
        PieceKind::Number { label, .. } => (label.as_str(), u(80)),
        PieceKind::Text { label, .. } => (label.as_str(), r.w),
        _ => ("", r.w),
    };
    let lw = label_w(p, label);
    let x = r.x + lw;
    let w = w.min(r.right() - x).max(u(24));
    Rect::new(x, r.y + (r.h - u(28)) / 2, w, u(28))
}

/// A number box's up and down arrows, at its box's right end.
fn arrows(b: Rect) -> (Rect, Rect) {
    let aw = u(18);
    let x = b.right() - aw - 1;
    (Rect::new(x, b.y + 1, aw, b.h / 2 - 1), Rect::new(x, b.y + b.h / 2, aw, b.h - b.h / 2 - 1))
}

/// Lays out `sheet` in the Backstage's page, from (`px`, `y`), `pw` wide, down to `foot`; the
/// preview over the page's right side, from `top` to `bottom`.
#[allow(clippy::too_many_arguments)]
pub(super) fn lay_out(p: &mut dyn Painter, pl: &mut Placed, sheet: &Sheet, px: i32, pw: i32, y: i32, foot: i32, (top, right, bottom): (i32, i32, i32)) {
    let wide = sheet.preview.is_some() && pw >= u(620);
    let cw = if wide { u(300).min(pw) } else { pw };
    let column = Rect::new(px, y, cw, (foot - y).max(0));
    pl.column = Some(column);
    // the rows: each piece's place in the column, from its top
    let mut places: Vec<Rect> = Vec::with_capacity(sheet.pieces.len());
    let (mut cy, mut row_h, mut row_from) = (0, 0, 0usize);
    for (i, piece) in sheet.pieces.iter().enumerate() {
        let after = places.last().copied().filter(|_| piece.beside);
        let x = after.map(|a| a.right() + u(16)).unwrap_or(px);
        let room = (px + cw - x).max(u(24));
        let (w, h) = size_of(p, piece, room);
        if after.is_none() {
            // a new row: the one before centred on its tallest
            if i > 0 {
                cy += row_h + u(8);
            }
            row_h = 0;
            row_from = i;
        }
        if h > row_h {
            row_h = h;
            for r in &mut places[row_from..] {
                r.y = cy + (row_h - r.h) / 2;
            }
        }
        places.push(Rect::new(x, cy + (row_h - h) / 2, w, h));
    }
    let content = if places.is_empty() { 0 } else { cy + row_h };
    let most = (content - column.h).max(0);
    let scroll = sheet.top.clamp(0, most);
    pl.sheet_top = scroll;
    pl.sheet_most = most;
    for (i, (piece, r)) in sheet.pieces.iter().zip(&places).enumerate() {
        let r = Rect::new(r.x, r.y + y - scroll, r.w, r.h);
        if r.y < column.y || r.bottom() > column.bottom() || r.w <= 0 {
            continue;
        }
        match &piece.kind {
            PieceKind::Heading(_) | PieceKind::Words(_) => pl.parts.push((r, Part::Piece(i))),
            PieceKind::Number { .. } => {
                pl.parts.push((r, Part::Field(i)));
                let (up, down) = arrows(field_box(p, piece, r));
                pl.parts.push((up, Part::Step(i, true)));
                pl.parts.push((down, Part::Step(i, false)));
            }
            PieceKind::Text { .. } => pl.parts.push((r, Part::Field(i))),
            _ => pl.parts.push((r, Part::Piece(i))),
        }
    }
    // the preview, right of the column, the page's whole height
    let Some(pv) = sheet.preview.as_ref().filter(|_| wide) else { return };
    let area = Rect::new(px + cw + u(28), top, right - (px + cw + u(28)), bottom - top);
    if area.w < u(120) || area.h < u(120) {
        return;
    }
    pl.preview_area = Some(area);
    let bar = Rect::new(area.x, area.bottom() - u(40), area.w, u(40));
    let view = Rect::new(area.x, area.y, area.w, area.h - bar.h);
    pl.preview = Some(view);
    pl.parts.push((view, Part::Preview));
    if let Some(size) = pv.sizes.get(pv.page) {
        let (r, s, _) = paper(view, *size, pv.zoom, pv.scroll);
        pl.own = Some((pv.id.clone(), r));
        pl.percent = s;
    }
    // the zoom at the bottom right: its percent, −, the slider, +, the whole page
    let zoomed = area.w >= u(420);
    let mut zx = bar.right() - u(12);
    if zoomed {
        let mid = bar.y + bar.h / 2;
        let fit = Rect::new(zx - u(28), mid - u(14), u(28), u(28));
        let plus = Rect::new(fit.x - u(8) - u(22), mid - u(11), u(22), u(22));
        let track = Rect::new(plus.x - u(4) - u(110), mid - u(9), u(110), u(18));
        let minus = Rect::new(track.x - u(4) - u(22), mid - u(11), u(22), u(22));
        pl.parts.push((fit, Part::ZoomFit));
        pl.parts.push((plus, Part::ZoomIn));
        pl.parts.push((track, Part::ZoomTrack));
        pl.parts.push((minus, Part::ZoomOut));
        zx = minus.x - u(52);
    }
    // ◀ [n] จาก N ▶ in the middle of what is left
    let of = format!("จาก {}", pv.count());
    let of_w = p.width(&of, words(), false) as i32;
    let group = u(28) + u(6) + u(44) + u(8) + of_w + u(8) + u(28);
    let room = Rect::new(bar.x, bar.y, zx - bar.x, bar.h);
    if room.w >= group {
        let gx = room.x + (room.w - group) / 2;
        let mid = bar.y + bar.h / 2;
        pl.parts.push((Rect::new(gx, mid - u(14), u(28), u(28)), Part::Prev));
        pl.parts.push((Rect::new(gx + u(34), mid - u(13), u(44), u(26)), Part::PageBox));
        pl.parts.push((Rect::new(gx + group - u(28), mid - u(14), u(28), u(28)), Part::Next));
        pl.of = Some((gx + u(34) + u(44) + u(8), base(bar, words()), of));
    }
}

/// A click on `part` of the sheet: what it changed here, what the program must do.
pub(super) fn press(pl: &Placed, sheet: &mut Sheet, part: &Part, x: i32) -> Press {
    let keep = match part {
        Part::Field(i) => sheet.pieces.get(*i).map(|p| p.id.clone()),
        Part::PageBox => Some(Sheet::PAGE_BOX.to_string()),
        _ => None,
    };
    if sheet.focus.is_some() && sheet.focus != keep {
        sheet.blur();
    }
    let page = |sheet: &mut Sheet, to: i64| {
        let Some(pv) = sheet.preview.as_mut() else { return Press::Shown };
        let to = to.clamp(0, pv.count().saturating_sub(1) as i64) as usize;
        if to == pv.page {
            return Press::Shown;
        }
        pv.show(to);
        Press::Changed(pv.id.clone())
    };
    match *part {
        Part::Piece(i) => {
            let Some(piece) = sheet.pieces.get(i).filter(|p| !p.off) else { return Press::Shown };
            match piece.kind {
                PieceKind::Big { .. } | PieceKind::Link(_) => Press::Pressed(piece.id.clone()),
                PieceKind::Pick { .. } => Press::Pick(piece.id.clone()),
                _ => Press::Shown,
            }
        }
        Part::Field(i) => {
            let focus = sheet.focus.clone();
            let Some(piece) = sheet.pieces.get_mut(i).filter(|p| !p.off) else { return Press::Shown };
            if focus.as_deref() != Some(piece.id.as_str()) {
                match &mut piece.kind {
                    PieceKind::Number { n, .. } => n.edit.select_all(),
                    PieceKind::Text { edit, .. } => edit.caret = edit.text.len(),
                    _ => {}
                }
                let id = piece.id.clone();
                sheet.focus = Some(id);
            }
            Press::Shown
        }
        Part::Step(i, up) => {
            let Some(piece) = sheet.pieces.get_mut(i).filter(|p| !p.off) else { return Press::Shown };
            if let PieceKind::Number { n, .. } = &mut piece.kind {
                n.step_by(if up { 1 } else { -1 });
            }
            Press::Changed(piece.id.clone())
        }
        Part::Prev => {
            let at = sheet.preview.as_ref().map(|p| p.page as i64).unwrap_or(0);
            page(sheet, at - 1)
        }
        Part::Next => {
            let at = sheet.preview.as_ref().map(|p| p.page as i64).unwrap_or(0);
            page(sheet, at + 1)
        }
        Part::PageBox => {
            if sheet.focus.as_deref() != Some(Sheet::PAGE_BOX) {
                if let Some(pv) = sheet.preview.as_mut() {
                    pv.typed.select_all();
                }
                sheet.focus = Some(Sheet::PAGE_BOX.into());
            }
            Press::Shown
        }
        Part::ZoomOut | Part::ZoomIn => {
            if let Some(pv) = sheet.preview.as_mut() {
                let now = pv.zoom.unwrap_or(pl.percent);
                // on to the next ten per cent, as Word's − and +
                let k = (now / ZOOM_STEP).round();
                let to = if *part == Part::ZoomIn { k + 1.0 } else { k - 1.0 } * ZOOM_STEP;
                pv.zoom = Some(to.clamp(ZOOM_MIN, ZOOM_MAX));
            }
            Press::Shown
        }
        Part::ZoomTrack => {
            sheet.sliding = true;
            drag(pl, sheet, x);
            Press::Shown
        }
        Part::ZoomFit => {
            if let Some(pv) = sheet.preview.as_mut() {
                pv.zoom = None;
                pv.scroll = 0;
            }
            Press::Shown
        }
        _ => Press::Shown,
    }
}

/// The slider's thumb dragged to `x` (while [`Sheet::sliding`]). True when the zoom changed.
pub(super) fn drag(pl: &Placed, sheet: &mut Sheet, x: i32) -> bool {
    let Some(track) = pl.parts.iter().find(|(_, p)| *p == Part::ZoomTrack).map(|(r, _)| *r) else { return false };
    let Some(pv) = sheet.preview.as_mut().filter(|_| sheet.sliding) else { return false };
    let z = zoom_at((x - track.x) as f32 / track.w.max(1) as f32);
    // a hair either side of 100% is 100% (the middle is easy to find)
    let z = if (z - 1.0).abs() < 0.04 { 1.0 } else { (z * 100.0).round() / 100.0 };
    let changed = pv.zoom != Some(z);
    pv.zoom = Some(z);
    changed
}

/// The wheel at (x, y), `lines` notches (down when positive): the preview goes through its pages
/// (a page larger than the view scrolled through first), the column scrolls. True when it was
/// over the sheet.
pub(super) fn wheel(pl: &Placed, sheet: &mut Sheet, x: i32, y: i32, lines: i32) -> bool {
    if let (Some(view), Some(pv)) = (pl.preview, sheet.preview.as_mut()) {
        if pl.preview_area.is_some_and(|a| a.contains(x, y)) {
            let n = pv.count();
            if n == 0 || lines == 0 {
                return true;
            }
            let (_, _, most) = paper(view, pv.sizes[pv.page.min(n - 1)], pv.zoom, pv.scroll);
            if most == 0 {
                let to = (pv.page as i64 + lines.signum() as i64).clamp(0, n as i64 - 1) as usize;
                if to != pv.page {
                    pv.show(to);
                }
                return true;
            }
            let at = pv.scroll.clamp(0, most);
            let to = at.saturating_add(lines.saturating_mul(u(60)));
            if to > most && at >= most && pv.page + 1 < n {
                pv.show(pv.page + 1);
            } else if to < 0 && at <= 0 && pv.page > 0 {
                pv.show(pv.page - 1);
                // the page before from its foot
                pv.scroll = paper(view, pv.sizes[pv.page], pv.zoom, 0).2;
            } else {
                pv.scroll = to.clamp(0, most);
            }
            return true;
        }
    }
    if pl.column.is_some_and(|c| c.contains(x, y)) {
        sheet.top = (pl.sheet_top + lines.saturating_mul(u(40))).clamp(0, pl.sheet_most);
        return true;
    }
    false
}

/// A key for the sheet: typed into the box with the keyboard (Enter keeps it: a page typed shown,
/// a number put within its bounds); with none, ← ↑ the page before, → ↓ the next, Home End the
/// first and the last. None: the key is the program's.
pub(super) fn key(sheet: &mut Sheet, k: EditKey) -> Option<Press> {
    let Some(f) = sheet.focus.clone() else {
        let pv = sheet.preview.as_mut()?;
        let n = pv.count();
        let to = match k {
            EditKey::Left | EditKey::Up => pv.page.saturating_sub(1),
            EditKey::Right | EditKey::Down => (pv.page + 1).min(n.saturating_sub(1)),
            EditKey::Home => 0,
            EditKey::End => n.saturating_sub(1),
            EditKey::Char(_) => return Some(Press::Shown),
            _ => return None,
        };
        if to == pv.page {
            return Some(Press::Shown);
        }
        pv.show(to);
        return Some(Press::Changed(pv.id.clone()));
    };
    let size = words();
    if f == Sheet::PAGE_BOX {
        let pv = sheet.preview.as_mut()?;
        if k == EditKey::Enter {
            let before = pv.page;
            sheet.blur();
            let pv = sheet.preview.as_ref()?;
            return Some(if pv.page != before { Press::Changed(pv.id.clone()) } else { Press::Shown });
        }
        edit::key(&mut crate::grid::Plain, &mut pv.typed, k, true, size, u(36) as f32);
        return Some(Press::Shown);
    }
    if k == EditKey::Enter {
        sheet.blur();
        return Some(Press::Changed(f));
    }
    let piece = sheet.get_mut(&f)?;
    let id = piece.id.clone();
    let changed = match (&mut piece.kind, k) {
        (PieceKind::Number { n, .. }, EditKey::Up | EditKey::Down) => {
            n.step_by(if k == EditKey::Up { 1 } else { -1 });
            true
        }
        (PieceKind::Number { n, .. }, _) => edit::key(&mut crate::grid::Plain, &mut n.edit, k, true, size, u(56) as f32),
        (PieceKind::Text { edit: e, .. }, _) => edit::key(&mut crate::grid::Plain, e, k, true, size, u(160) as f32),
        _ => false,
    };
    Some(if changed { Press::Changed(id) } else { Press::Shown })
}

/// Draws the sheet laid out in `pl`; `lit(part key)` how lit each part is under the pointer.
pub(super) fn draw(p: &mut dyn Painter, pl: &Placed, sheet: &Sheet, t: &Theme, lit: &dyn Fn(&str) -> f32) {
    let line = if t.glass { rgba(150, 255, 200, 46) } else { t.lit(90) };
    if let Some(area) = pl.preview_area {
        // the preview's ground, a little darker than the page; the paper on it with a shadow
        let ground = if t.glass { rgba(0, 0, 0, 70) } else { Theme::solid(ribbon::mix(t.window, t.text, 0.07)) };
        p.fill(area, ground);
        if let (Some(view), Some((_, r))) = (pl.preview, pl.own.as_ref()) {
            p.clip(Some(view));
            for (g, a) in [(5, 14u8), (3, 22), (1, 40)] {
                p.fill(Rect::new(r.x - g + 2, r.y - g + 3, r.w + 2 * g, r.h + 2 * g), rgba(0, 0, 0, a));
            }
            p.fill(*r, rgba(255, 255, 255, 255));
            p.clip(None);
        } else if let Some(view) = pl.preview {
            let say = "ไม่มีหน้าให้ดู";
            let w = p.width(say, words(), false) as i32;
            p.text(say, words(), view.x + (view.w - w) / 2, view.y + view.h / 2, t.dim, false);
        }
        p.fill(Rect::new(area.x, area.bottom() - u(40), area.w, 1), line);
    }
    if let Some(c) = pl.column {
        p.clip(Some(Rect::new(c.x - u(4), c.y, c.w + u(8), c.h)));
    }
    let pv = sheet.preview.as_ref();
    for (pr, part) in &pl.parts {
        let k = lit(&part.key());
        let piece = match part {
            Part::Piece(i) | Part::Field(i) => sheet.pieces.get(*i),
            _ => None,
        };
        match (part, piece) {
            (Part::Piece(_), Some(piece)) => draw_piece(p, *pr, piece, k, t, line),
            (Part::Field(_), Some(piece)) => draw_field(p, *pr, piece, sheet.focus.as_deref() == Some(piece.id.as_str()), t),
            (Part::Step(_, up), _) => {
                let ink = t.text;
                if k > 0.01 {
                    p.round(*pr, 3.0, &mut |_, _, _| t.lit((40.0 * k.min(1.2)) as u8));
                }
                let (cx, cy) = (pr.x + pr.w / 2, pr.y + pr.h / 2);
                for i in 0..3 {
                    let w = 7 - 2 * i;
                    let y = if *up { cy + 1 - i } else { cy - 1 + i };
                    p.fill(Rect::new(cx - w / 2, y, w, 1), rgba(ink.0, ink.1, ink.2, 220));
                }
            }
            _ => {}
        }
    }
    p.clip(None);
    // the preview's bar
    for (pr, part) in &pl.parts {
        let k = lit(&part.key());
        let hover = |p: &mut dyn Painter| {
            if k > 0.01 {
                p.round(*pr, 5.0, &mut |_, _, _| t.lit((40.0 * k.min(1.2)) as u8));
            }
        };
        match part {
            Part::Prev | Part::Next => {
                let n = pv.map(|v| v.count()).unwrap_or(0);
                let at = pv.map(|v| v.page).unwrap_or(0);
                let can = if *part == Part::Prev { at > 0 } else { at + 1 < n };
                if can {
                    hover(p);
                }
                let ink = if can { t.text } else { ribbon::mix(t.dim, t.window, 0.4) };
                let (cx, cy) = (pr.x + pr.w / 2, pr.y + pr.h / 2);
                for i in 0..6 {
                    let x = if *part == Part::Prev { cx - 3 + i } else { cx + 2 - i };
                    p.fill(Rect::new(x, cy - i, 1, 2 * i + 1), Theme::solid(ink));
                }
            }
            Part::PageBox => {
                if let Some(v) = pv {
                    edit::draw_in(p, &v.typed, *pr, 10, true, sheet.focus.as_deref() == Some(Sheet::PAGE_BOX), 0.0, "", t);
                }
            }
            Part::ZoomOut | Part::ZoomIn => {
                hover(p);
                let (cx, cy) = (pr.x + pr.w / 2, pr.y + pr.h / 2);
                p.fill(Rect::new(cx - 5, cy, 11, 1), Theme::solid(t.text));
                if *part == Part::ZoomIn {
                    p.fill(Rect::new(cx, cy - 5, 1, 11), Theme::solid(t.text));
                }
            }
            Part::ZoomTrack => {
                let mid = pr.y + pr.h / 2;
                p.fill(Rect::new(pr.x, mid, pr.w, 1), Theme::solid(t.dim));
                // 100%: a mark in the middle
                p.fill(Rect::new(pr.x + pr.w / 2, mid - 4, 1, 9), Theme::solid(t.dim));
                let z = pv.and_then(|v| v.zoom).unwrap_or(pl.percent);
                let tx = pr.x + (place_of(z) * pr.w as f32).round() as i32;
                let thumb = Rect::new(tx - u(3), pr.y + 1, u(6), pr.h - 2);
                p.round(thumb, 2.0, &mut |_, _, _| Theme::solid(if k > 0.01 || sheet.sliding { t.accent } else { t.text }));
                // the percent before −
                let words_z = format!("{}%", (pl.percent * 100.0).round() as i32);
                let w = p.width(&words_z, small(), false) as i32;
                p.text(&words_z, small(), pr.x - u(4) - u(22) - u(6) - w, base(*pr, small()), t.text, false);
            }
            Part::ZoomFit => {
                hover(p);
                let fitted = pv.is_some_and(|v| v.zoom.is_none());
                if fitted {
                    p.round(*pr, 5.0, &mut |_, _, d| if d > -1.2 { Theme::solid(t.accent) } else { t.lit(30) });
                }
                ribbon::draw_icon(p, "one-page", pr.x + (pr.w - u(20)) / 2, pr.y + (pr.h - u(20)) / 2, u(20), t.text, false);
            }
            _ => {}
        }
    }
    if let Some((x, y, of)) = &pl.of {
        p.text(of, words(), *x, *y, t.text, false);
    }
}

/// A piece that is not a box: a heading, words, the big button, a pick, a link.
fn draw_piece(p: &mut dyn Painter, r: Rect, piece: &Piece, k: f32, t: &Theme, line: u32) {
    let ink = if piece.off { t.dim } else { t.text };
    let k = if piece.off { 0.0 } else { k };
    match &piece.kind {
        PieceKind::Heading(w) => {
            let size = crate::desktop::text(14.0);
            let s = fit(p, w, size, true, r.w as f32);
            let tw = p.text(&s, size, r.x, base(r, size), t.text, true) as i32;
            let lx = r.x + tw + u(10);
            if lx < r.right() {
                p.fill(Rect::new(lx, r.y + r.h / 2 + 1, r.right() - lx, 1), line);
            }
        }
        PieceKind::Words(w) => {
            let mut y = r.y;
            if !piece.title.is_empty() {
                let s = fit(p, &piece.title, words(), true, r.w as f32);
                p.text(&s, words(), r.x, base(Rect::new(r.x, y, r.w, u(20)), words()), t.text, true);
                y += u(20);
            }
            for line in w.split('\n') {
                let row = Rect::new(r.x, y, r.w, if w.contains('\n') || !piece.title.is_empty() { u(20) } else { r.h });
                let s = fit(p, line, small(), false, r.w as f32);
                p.text(&s, small(), r.x, base(row, small()), t.dim, false);
                y += u(20);
            }
        }
        PieceKind::Big { words: w, icon } => {
            let rim = rgba(t.rim.0, t.rim.1, t.rim.2, if k > 0.01 { 160 } else { 90 });
            let fill = t.lit((14.0 + 36.0 * k.min(1.2)) as u8);
            p.round(r, 8.0, &mut |_, _, d| if d > -1.2 { rim } else { fill });
            let s = u(36);
            ribbon::draw_icon(p, icon, r.x + (r.w - s) / 2, r.y + u(12), s, ink, piece.off);
            let size = words();
            let s = fit(p, w, size, false, (r.w - u(8)) as f32);
            let tw = p.width(&s, size, false) as i32;
            p.text(&s, size, r.x + (r.w - tw) / 2, r.bottom() - u(14), ink, false);
        }
        PieceKind::Pick { options, chosen } => {
            let rim = rgba(t.rim.0, t.rim.1, t.rim.2, if k > 0.01 { 150 } else { 70 });
            let fill = if k > 0.01 { t.lit((26.0 * k.min(1.2)) as u8) } else { rgba(0, 0, 0, 0) };
            p.round(r, 6.0, &mut |_, _, d| if d > -1.2 { rim } else { fill });
            let c = options.get(*chosen).cloned().unwrap_or_default();
            let s = u(32);
            let mut x = r.x + u(10);
            if !c.icon.is_empty() {
                ribbon::draw_icon(p, &c.icon, x, r.y + (r.h - s) / 2, s, ink, piece.off);
            }
            x += s + u(12);
            let room = (r.right() - u(28) - x) as f32;
            let a = fit(p, &c.words, words(), false, room);
            p.text(&a, words(), x, r.y + r.h / 2 - u(3), ink, false);
            let b = fit(p, &c.detail, small(), false, room);
            p.text(&b, small(), x, r.y + r.h / 2 + u(14), t.dim, false);
            // ▾
            let (cx, cy) = (r.right() - u(16), r.y + r.h / 2);
            for i in 0..4 {
                let w = 9 - 2 * i;
                p.fill(Rect::new(cx - w / 2, cy - 2 + i, w, 1), Theme::solid(ink));
            }
        }
        PieceKind::Link(w) => {
            let c = if piece.off { t.dim } else { ribbon::mix(t.accent, t.text, 0.15 * k.min(1.0)) };
            let s = fit(p, w, words(), false, r.w as f32);
            let tw = p.text(&s, words(), r.x, base(r, words()), c, false) as i32;
            if k > 0.01 {
                p.fill(Rect::new(r.x, base(r, words()) + 2, tw, 1), Theme::solid(c));
            }
        }
        PieceKind::Number { .. } | PieceKind::Text { .. } => {}
    }
}

/// A number box or a line: its label, its box (the caret when it has the keyboard).
fn draw_field(p: &mut dyn Painter, r: Rect, piece: &Piece, focused: bool, t: &Theme) {
    let ink = if piece.off { t.dim } else { t.text };
    let b = field_box(p, piece, r);
    let label = match &piece.kind {
        PieceKind::Number { label, .. } | PieceKind::Text { label, .. } => label.as_str(),
        _ => "",
    };
    if !label.is_empty() {
        let s = fit(p, label, words(), false, (b.x - r.x - u(6)).max(0) as f32);
        p.text(&s, words(), r.x, base(r, words()), ink, false);
    }
    match &piece.kind {
        PieceKind::Number { n, .. } => {
            let (up, _) = arrows(b);
            let inner = Rect::new(b.x, b.y, up.x - b.x + up.w + 1, b.h);
            edit::draw_in(p, &n.edit, inner, 10, true, focused && !piece.off, 0.0, "", t);
        }
        PieceKind::Text { edit: e, hint, .. } => {
            edit::draw_in(p, e, b, 10, true, focused && !piece.off, 0.0, hint, t);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::{draw as draw_backstage, parse, placed, press as press_backstage, typed, wheel as wheel_backstage, Part, Placed, Press, State};
    use super::*;
    use crate::{Rgb, Theme};

    /// Measures words as 7 pixels a letter and keeps what is written.
    #[derive(Default)]
    struct Mono {
        words: Vec<String>,
    }

    impl Painter for Mono {
        fn fill(&mut self, _: Rect, _: u32) {}
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: Rgb, b: bool) -> f32 {
            self.words.push(s.to_string());
            self.width(s, size, b)
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
    }

    const WORDS: &str = "home | หน้าแรก | home\n-\ninfo | ข้อมูล\nsave | บันทึก\nprint | พิมพ์ | print\nexport | ส่งออก\n";

    /// Word's พิมพ์ page as a program gives it: the big button with สำเนา beside it, the printer,
    /// the settings, a link; a preview of `n` A4 pages, the second landscape.
    fn print_page(n: usize) -> Sheet {
        let a4 = (793.7, 1122.5);
        let sizes = (0..n).map(|i| if i == 1 { (a4.1, a4.0) } else { a4 }).collect();
        Sheet::new("print")
            .piece(Piece::big("go", "พิมพ์", "print"))
            .piece(Piece::number("copies", "สำเนา:", 1.0, 1.0, 999.0).beside())
            .piece(Piece::heading("เครื่องพิมพ์"))
            .piece(Piece::pick("printer", vec![Choice::new("print", "Microsoft Print to PDF", "พร้อม"), Choice::new("print", "เครื่องพิมพ์ห้องประชุม", "ออฟไลน์")], 0))
            .piece(Piece::link("props", "คุณสมบัติเครื่องพิมพ์"))
            .piece(Piece::heading("การตั้งค่า"))
            .piece(Piece::pick("range", vec![Choice::new("multi-page", "พิมพ์ทุกหน้า", "ทั้งเอกสาร"), Choice::new("one-page", "พิมพ์หน้าปัจจุบัน", "เฉพาะหน้านี้"), Choice::new("pages", "ช่วงที่กำหนด", "พิมพ์บางหน้า")], 0))
            .piece(Piece::text("pages", "หน้า:", "", "เช่น 1-3, 5"))
            .piece(Piece::pick("sides", vec![Choice::new("", "พิมพ์ด้านเดียว", "พิมพ์บนด้านเดียวของหน้ากระดาษ")], 0))
            .piece(Piece::link("setup", "ตั้งค่าหน้ากระดาษ"))
            .with_preview(Preview::new("preview", sizes))
    }

    fn state(n: usize) -> State {
        let mut st = State { page: "print".into(), now: Some(1_765_000_000), ..State::default() };
        st.set_sheet(print_page(n));
        st
    }

    fn drawn(r: Rect, st: &State, key: &str) -> (Placed, Mono) {
        let mut p = Mono::default();
        draw_backstage(&mut p, r, &parse(WORDS), Some(st), &Theme::default(), key, &|_| 0.0);
        (placed(key, r).expect("remembered"), p)
    }

    fn rect_of(pl: &Placed, part: &Part) -> Rect {
        pl.parts.iter().find(|(_, p)| p == part).map(|(r, _)| *r).unwrap_or_else(|| panic!("{part:?} not placed: {:?}", pl.parts))
    }

    fn click(pl: &Placed, st: &mut State, part: &Part) -> Option<Press> {
        let r = rect_of(pl, part);
        press_backstage(pl, &parse(WORDS), st, r.x + r.w / 2, r.y + r.h / 2)
    }

    fn sheet(st: &State) -> &Sheet {
        st.sheet("print").unwrap()
    }

    /// Word's ข้อมูล: a big button with a card of words beside it, its bold title over lines; the row as tall as the
    /// taller, the words all drawn, the title first.
    #[test]
    fn words_under_a_title_beside_a_big_button() {
        let r = Rect::new(0, 0, 1360, 800);
        let mut st = State { page: "info".into(), ..State::default() };
        st.set_sheet(
            Sheet::new("info")
                .piece(Piece::big("protect", "ป้องกันเอกสาร", "lock"))
                .piece(Piece::words("ใส่รหัสผ่าน\nหรือจำกัดการแก้ไข\nให้แก้ได้บางส่วน").titled("ป้องกันเอกสาร").beside())
                .piece(Piece::words("บรรทัดเดียว")),
        );
        let (pl, p) = drawn(r, &st, "t.info");
        let big = rect_of(&pl, &Part::Piece(0));
        let card = rect_of(&pl, &Part::Piece(1));
        assert_eq!(card.h, u(20) * 4 + u(2), "a title and three lines");
        assert!(card.x > big.right() && card.y >= big.y && card.bottom() <= big.bottom(), "beside it, in its row");
        assert!(rect_of(&pl, &Part::Piece(2)).y >= big.bottom(), "the next row under the taller");
        let at = |w: &str| p.words.iter().position(|x| x == w).unwrap_or_else(|| panic!("{w}: {:?}", p.words));
        assert!(at("ป้องกันเอกสาร") < at("ใส่รหัสผ่าน") && at("ใส่รหัสผ่าน") < at("ให้แก้ได้บางส่วน"));
        assert_eq!(rect_of(&pl, &Part::Piece(2)).h, u(22), "one line without a title: as before");
    }

    #[test]
    fn a_page_of_controls_is_laid_out_pressed_and_typed_in() {
        let r = Rect::new(0, 0, 1360, 800);
        let mut st = state(3);
        st.page = "home".into();
        let (pl, _) = drawn(r, &st, "s.page");
        // the side bar's พิมพ์ shows the program's page and says so
        assert_eq!(click(&pl, &mut st, &Part::Side(3)), Some(Press::Page("print".into())));
        assert_eq!(st.page(), "print");
        let (pl, p) = drawn(r, &st, "s.page");
        for w in ["พิมพ์", "สำเนา:", "เครื่องพิมพ์", "Microsoft Print to PDF", "พร้อม", "คุณสมบัติเครื่องพิมพ์", "พิมพ์ทุกหน้า", "ทั้งเอกสาร", "หน้า:", "จาก 3"] {
            assert!(p.words.iter().any(|x| x == w), "{w} not written: {:?}", p.words);
        }
        // สำเนา stands beside the big button, in its row
        let (big, copies) = (rect_of(&pl, &Part::Piece(0)), rect_of(&pl, &Part::Field(1)));
        assert!(copies.x > big.right() && copies.y > big.y && copies.bottom() < big.bottom(), "{big:?} {copies:?}");
        assert_eq!(click(&pl, &mut st, &Part::Piece(0)), Some(Press::Pressed("go".into())));
        assert_eq!(click(&pl, &mut st, &Part::Piece(4)), Some(Press::Pressed("props".into())));
        // the arrows, then typing over the number (all of it chosen by the click), Enter
        assert_eq!(click(&pl, &mut st, &Part::Step(1, true)), Some(Press::Changed("copies".into())));
        assert_eq!(sheet(&st).number("copies"), Some(2.0));
        assert_eq!(click(&pl, &mut st, &Part::Field(1)), Some(Press::Shown));
        assert_eq!(sheet(&st).focus.as_deref(), Some("copies"));
        assert_eq!(typed(Some(&pl), &mut st, EditKey::Char('๕')), Some(Press::Changed("copies".into())));
        assert_eq!(typed(Some(&pl), &mut st, EditKey::Up), Some(Press::Changed("copies".into())));
        assert_eq!(typed(Some(&pl), &mut st, EditKey::Enter), Some(Press::Changed("copies".into())));
        assert_eq!((sheet(&st).number("copies"), sheet(&st).focus.clone()), (Some(6.0), None));
        // what if: a number typed past its bounds, or none at all, is kept within them
        st.sheet_mut("print").unwrap().set_text("copies", "5000");
        assert_eq!(sheet(&st).number("copies"), Some(999.0));
        click(&pl, &mut st, &Part::Field(1));
        typed(Some(&pl), &mut st, EditKey::Backspace);
        typed(Some(&pl), &mut st, EditKey::Enter);
        assert_eq!(sheet(&st).number("copies"), Some(1.0));
        // a line typed in
        click(&pl, &mut st, &Part::Field(7));
        for c in "1-3, 5".chars() {
            typed(Some(&pl), &mut st, EditKey::Char(c));
        }
        assert_eq!(sheet(&st).text_of("pages").as_deref(), Some("1-3, 5"));
        // a pick: its menu, rows of two lines, the one in force dotted; a row chosen is kept
        assert_eq!(click(&pl, &mut st, &Part::Piece(6)), Some(Press::Pick("range".into())));
        assert_eq!(sheet(&st).focus, None, "a click elsewhere takes the keyboard from the line");
        let row = rect_of(&pl, &Part::Piece(6));
        let m = sheet(&st).menu_for("range", row).unwrap();
        assert_eq!(m.items.len(), 3);
        assert_eq!((m.items[2].id.as_str(), m.items[2].detail.as_str()), ("range=2", "พิมพ์บางหน้า"));
        assert!(m.items[0].checked && m.width >= row.w);
        let sh = st.sheet_mut("print").unwrap();
        assert_eq!(sh.choose("range=2").as_deref(), Some("range"));
        assert_eq!(sh.chosen("range"), Some(2));
        // what if: rows not there, or not a pick's
        assert_eq!(sh.choose("range=9"), None);
        assert_eq!(sh.choose("copies=1"), None);
        assert_eq!(sh.choose("nothing"), None);
        assert_eq!(sh.chosen("range"), Some(2));
        let (_, p) = drawn(r, &st, "s.page");
        assert!(p.words.iter().any(|w| w == "ช่วงที่กำหนด"), "the pick shows the choice: {:?}", p.words);
    }

    #[test]
    fn the_preview_turns_pages_zooms_and_scrolls() {
        let r = Rect::new(0, 0, 1360, 800);
        let mut st = state(3);
        let (pl, _) = drawn(r, &st, "s.pv");
        let view = pl.preview.expect("a preview");
        let (id, paper) = pl.own.clone().expect("the paper for the program");
        assert_eq!(id, "preview");
        // the whole A4 page in view, its shape kept
        assert!(view.contains(paper.x, paper.y) && view.contains(paper.right() - 1, paper.bottom() - 1), "{paper:?} in {view:?}");
        assert!((paper.w as f32 / paper.h as f32 - 793.7 / 1122.5).abs() < 0.01);
        assert!(pl.parts.iter().all(|(r, _)| r.right() <= 1360 && r.bottom() <= 800));
        // ▶ ◀, the wheel, the keys
        assert_eq!(click(&pl, &mut st, &Part::Next), Some(Press::Changed("preview".into())));
        assert_eq!(sheet(&st).preview.as_ref().unwrap().page, 1);
        let (pl, _) = drawn(r, &st, "s.pv");
        let (_, wide) = pl.own.clone().unwrap();
        assert!(wide.w > wide.h, "the landscape page lies on its side");
        assert!(wheel_backstage(&pl, &mut st, view.x + 10, view.y + 10, 1));
        assert_eq!(sheet(&st).preview.as_ref().unwrap().page, 2);
        assert!(wheel_backstage(&pl, &mut st, view.x + 10, view.y + 10, 5), "past the end: the last kept");
        assert_eq!(sheet(&st).preview.as_ref().unwrap().page, 2);
        let (pl, _) = drawn(r, &st, "s.pv");
        assert_eq!(click(&pl, &mut st, &Part::Next), Some(Press::Shown), "no page after the last");
        assert_eq!(typed(Some(&pl), &mut st, EditKey::Home), Some(Press::Changed("preview".into())));
        assert_eq!(typed(Some(&pl), &mut st, EditKey::Left), Some(Press::Shown));
        assert_eq!(typed(Some(&pl), &mut st, EditKey::End), Some(Press::Changed("preview".into())));
        // the page box: a page typed, Enter; a page that is not there puts the number back
        let (pl, _) = drawn(r, &st, "s.pv");
        click(&pl, &mut st, &Part::PageBox);
        typed(Some(&pl), &mut st, EditKey::Char('2'));
        assert_eq!(typed(Some(&pl), &mut st, EditKey::Enter), Some(Press::Changed("preview".into())));
        assert_eq!(sheet(&st).preview.as_ref().unwrap().page, 1);
        click(&pl, &mut st, &Part::PageBox);
        for c in "99".chars() {
            typed(Some(&pl), &mut st, EditKey::Char(c));
        }
        typed(Some(&pl), &mut st, EditKey::Enter);
        let pv = sheet(&st).preview.clone().unwrap();
        assert_eq!((pv.page, pv.typed.text.as_str()), (1, "2"));
        // the zoom: + from the whole page goes on to the next ten per cent; − ; the slider; whole page
        let (pl, _) = drawn(r, &st, "s.pv");
        let fit = pl.percent;
        click(&pl, &mut st, &Part::ZoomIn);
        let z = sheet(&st).preview.as_ref().unwrap().zoom.unwrap();
        assert!(z > fit && (z * 10.0 - (z * 10.0).round()).abs() < 1e-4, "{fit} -> {z}");
        let (pl, _) = drawn(r, &st, "s.pv");
        let track = rect_of(&pl, &Part::ZoomTrack);
        press_backstage(&pl, &parse(WORDS), &mut st, track.x + track.w / 2, track.y + 2);
        assert_eq!(sheet(&st).preview.as_ref().unwrap().zoom, Some(1.0), "the middle is 100%");
        assert!(super::super::drag(&pl, &mut st, track.right() + 50));
        assert_eq!(sheet(&st).preview.as_ref().unwrap().zoom, Some(ZOOM_MAX));
        assert!(super::super::release(&mut st));
        assert!(!super::super::drag(&pl, &mut st, track.x), "let go: it stays");
        // at 500% a page is far taller than the view: the wheel scrolls it, then the next page
        st.sheet_mut("print").unwrap().preview.as_mut().unwrap().show(0);
        let (pl, _) = drawn(r, &st, "s.pv");
        let (_, big) = pl.own.clone().unwrap();
        assert!(big.h > view.h * 3);
        wheel_backstage(&pl, &mut st, view.x + 10, view.y + 10, 3);
        let pv = sheet(&st).preview.clone().unwrap();
        assert_eq!(pv.page, 0);
        assert!(pv.scroll > 0);
        wheel_backstage(&pl, &mut st, view.x + 10, view.y + 10, 100_000);
        wheel_backstage(&pl, &mut st, view.x + 10, view.y + 10, 1);
        assert_eq!(sheet(&st).preview.as_ref().unwrap().page, 1, "at its foot the wheel goes on to the next page");
        wheel_backstage(&pl, &mut st, view.x + 10, view.y + 10, -1);
        let pv = sheet(&st).preview.clone().unwrap();
        assert!(pv.page == 0 && pv.scroll > 0, "back to the page before, at its foot");
        let (pl, _) = drawn(r, &st, "s.pv");
        click(&pl, &mut st, &Part::ZoomFit);
        assert_eq!(sheet(&st).preview.as_ref().unwrap().zoom, None);
        // what if: zoom and slider places out of range, odd numbers
        assert_eq!(zoom_at(-5.0), ZOOM_MIN);
        assert_eq!(zoom_at(f32::NAN), 1.0);
        assert!((place_of(zoom_at(0.3)) - 0.3).abs() < 1e-5 && (place_of(zoom_at(0.8)) - 0.8).abs() < 1e-5);
        assert_eq!(super::paper(view, (100.0, 100.0), Some(1e9), 0).1, ZOOM_MAX);
    }

    #[test]
    fn a_narrow_short_window_or_no_pages_keep_everything_inside() {
        // narrow: no preview, the column takes the page
        let st = state(3);
        let (pl, _) = drawn(Rect::new(0, 0, 700, 800), &st, "s.narrow");
        assert!(pl.preview.is_none() && pl.own.is_none());
        assert!(pl.parts.iter().any(|(_, p)| *p == Part::Piece(0)));
        // short: the column scrolls; what is out of view is not placed
        let mut st = state(3);
        let r = Rect::new(0, 0, 1360, 360);
        let (pl, _) = drawn(r, &st, "s.short");
        assert!(pl.sheet_most > 0);
        assert!(!pl.parts.iter().any(|(_, p)| *p == Part::Piece(9)), "the last link is below");
        let c = pl.column.unwrap();
        assert!(wheel_backstage(&pl, &mut st, c.x + 5, c.y + 5, 100));
        assert_eq!(sheet(&st).top, pl.sheet_most);
        let (pl, _) = drawn(r, &st, "s.short");
        assert!(pl.parts.iter().any(|(_, p)| *p == Part::Piece(9)) && !pl.parts.iter().any(|(_, p)| *p == Part::Piece(0)));
        for r in [Rect::new(0, 0, 1360, 360), Rect::new(0, 0, 300, 200), Rect::new(0, 0, 60, 40), Rect::new(5, 5, 0, 0)] {
            let (pl, _) = drawn(r, &st, "s.tiny");
            for (pr, part) in &pl.parts {
                assert!(pr.x >= r.x && pr.right() <= r.right() && pr.bottom() <= r.bottom(), "{part:?} at {pr:?} outside {r:?}");
            }
        }
        // no pages: the preview says so, nothing for the program to draw; thousands: one drawn
        let mut st = state(0);
        let (pl, p) = drawn(Rect::new(0, 0, 1360, 800), &st, "s.none");
        assert!(pl.own.is_none() && p.words.iter().any(|w| w == "ไม่มีหน้าให้ดู"));
        assert!(wheel_backstage(&pl, &mut st, pl.preview.unwrap().x + 5, pl.preview.unwrap().y + 5, 1));
        let st = state(5000);
        let (pl, p) = drawn(Rect::new(0, 0, 1360, 800), &st, "s.many");
        assert!(pl.own.is_some() && p.words.iter().any(|w| w == "จาก 5000"));
    }

    #[test]
    fn the_form_opens_a_pick_s_menu_keeps_its_row_and_lets_the_program_draw_the_page() {
        use crate::{Control, Form, Kind, Live, BOTTOM, LEFT, RIGHT, TOP};
        let c = |kind, id, text, class, bounds| Control { kind, id, text, bounds, anchor: LEFT | TOP | RIGHT | BOTTOM, class, image: "", font_size: 0, bold: false, on_click: "" };
        let controls = [c(Kind::Panel, "pages", "", "document", [0, 100, 1360, 700]), c(Kind::Panel, "backstage", WORDS, "backstage", [0, 0, 1360, 800])];
        let form = Form { name: "T", title: "", size: [1360, 800], controls: &controls };
        let area = Rect::new(0, 0, 1360, 800);
        let mut live = Live::default();
        live.hidden.insert("backstage".into());
        live.backstages.insert("backstage".into(), state(3));
        form.open_backstage(&mut live, "backstage");
        let mut p = Mono::default();
        let mut drew = Vec::new();
        crate::draw(&mut p, &form, area, &live, None);
        crate::draw_over_with(&mut p, &form, area, &live, None, &mut |_, id, r| drew.push((id.to_string(), r)));
        assert_eq!(drew.len(), 1);
        assert_eq!(drew[0].0, "preview");
        let pl = placed("T.backstage", area).unwrap();
        assert_eq!(Some(drew[0].1), pl.own.as_ref().map(|o| o.1));
        // a pick opens its menu under it; its row chosen is kept, as the program's menu(id) hears it
        let pick = rect_of(&pl, &Part::Piece(3));
        assert_eq!(form.press_backstage(area, &mut live, pick.x + 20, pick.y + 20), Some(Press::Pick("printer".into())));
        let m = live.menu.clone().expect("its menu");
        assert_eq!(m.items[1].words, "เครื่องพิมพ์ห้องประชุม");
        assert_eq!(m.items[1].detail, "ออฟไลน์");
        live.menu = None;
        assert_eq!(form.backstage_choose(&mut live, "printer=1").as_deref(), Some("printer"));
        assert_eq!(live.backstages["backstage"].sheet("print").unwrap().chosen("printer"), Some(1));
        assert_eq!(form.backstage_choose(&mut live, "bold"), None);
        // the boxes show an I-beam; keys type there and say so
        let copies = rect_of(&pl, &Part::Field(1));
        let b = field_box(&mut Mono::default(), &print_page(1).pieces[1], copies);
        assert_eq!(form.cursor_at(area, &live, b.x + 4, b.y + 4), crate::Cursor::Text);
        form.press_backstage(area, &mut live, b.x + 4, b.y + 4);
        assert_eq!(form.backstage_typed(area, &mut live, EditKey::Char('3')), Some(Press::Changed("copies".into())));
        assert!(form.backstage_key(area, &mut live, EditKey::Char('0')));
        assert_eq!(live.backstages["backstage"].sheet("print").unwrap().number("copies"), Some(30.0));
        // the slider dragged through the form, let go
        let track = rect_of(&pl, &Part::ZoomTrack);
        form.press_backstage(area, &mut live, track.x + 1, track.y + 2);
        assert!(form.drag_backstage(area, &mut live, track.x + track.w / 2));
        assert!(form.release_backstage(&mut live));
        assert!(!form.drag_backstage(area, &mut live, track.x));
        // closed: nothing of it drawn by the program
        form.close_backstage(&mut live, "backstage");
        let mut drew = 0;
        crate::draw_over_with(&mut p, &form, area, &live, None, &mut |_, _, _| drew += 1);
        assert_eq!(drew, 0);
    }
}
