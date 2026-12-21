//! A box that asks the person something and waits (modal): a message, perhaps a line to type, and
//! buttons, as a web page's `alert()`, `confirm()` and `prompt()` ask (HTML's simple dialogs) or a
//! program asks "save first?". The program opens it ([`crate::Live::dialog`]); phai-app draws it
//! over everything with the window dimmed behind, sends a button's id to the program
//! (`Program::dialog`), takes Enter as the main button and Escape as the cancel one, and types into
//! its line. It sits at the top middle of the window, under the toolbar, as Chrome puts a page's.

use crate::dialogparts::{self as parts, DialogKey, DialogPress, Page, PartKind, PartRects};
use crate::{edit, fit, rgba, Edit, Painter, Rect, Rgb, Theme};

/// A dialog open in the window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dialog {
    /// Who asks (a web page's site: "th.wikipedia.org บอกว่า").
    pub title: String,
    pub message: String,
    /// A line to type in (`prompt()`), with what is typed.
    pub input: Option<Edit>,
    /// (id, words), left to right; the last is the main one (Enter).
    pub buttons: Vec<(String, String)>,
    /// The button Escape presses (cancel), if any.
    pub cancel: Option<usize>,
    /// How far from the window's top it sits (under the toolbar).
    pub top: i32,
    /// Labelled lines to type in, one under another (a Find and Replace window: "ค้นหาคำว่า",
    /// "แทนที่ด้วย"); beside or instead of `input`. Tab and Shift+Tab move between them, a click
    /// focuses one. With none, `input` (if any) has the keyboard as it always had.
    pub fields: Vec<(String, Edit)>,
    /// The field with the keyboard (of `fields`).
    pub focus: usize,
    /// Tick boxes under the fields: (id, words, ticked). A click turns one. An id written
    /// `group=value` is a round choice (a radio button): choosing it takes the choice from the
    /// others of its group, and choosing it again keeps it ([`Dialog::toggle`], [`radio`]).
    pub ticks: Vec<(String, String, bool)>,
    /// A full settings window's pages (Word's Font window: แบบอักษร, ขั้นสูง), each of rows of
    /// parts ([`crate::dialogparts`]); with more than one, tabs across the top choose the page
    /// shown. Empty: a plain dialog, as before.
    pub pages: Vec<Page>,
    /// The page shown.
    pub page: usize,
    /// How wide it wants to be (0: 440); never wider than the window.
    pub width: i32,
    /// The part with the keyboard on the page shown: (row, column).
    pub part_focus: Option<(usize, usize)>,
    /// The last press on a box the program draws ([`PartKind::Own`]: a grid of symbols), from the
    /// box's top-left; the press answers `Pressed(id)` and the program reads it here.
    pub own_at: Option<(i32, i32)>,
    /// A picture at the top left, the title and words beside it (an app's icon when it is
    /// installed, as a message box's icon): the program gives it at the size to draw, at most
    /// [`PICTURE`] pixels a side (a larger one is not drawn).
    pub picture: Option<crate::Picture>,
    /// The window behind is not dimmed (Word's ค้นหาและแทนที่: the words found are seen as the window stays).
    pub clear: bool,
    /// A place in the area the card must not cover (the words found, in the area's units): the card moves below it,
    /// else above it, else stays where it was. None: where `top` puts it.
    pub dodge: Option<Rect>,
}

/// The largest picture a dialog draws beside its title ([`Dialog::picture`]).
pub const PICTURE: usize = 48;

/// The group of a round choice's id (`format=red` is in `format`); None for a tick box.
pub fn radio_group(id: &str) -> Option<&str> {
    id.split_once('=').map(|(g, _)| g)
}

/// The value chosen in `group` among a dialog's answered ticks (`format=red` gives `red`).
pub fn radio<'a>(ticks: &'a [(String, bool)], group: &str) -> Option<&'a str> {
    ticks.iter().find(|(id, on)| *on && radio_group(id) == Some(group)).and_then(|(id, _)| id.split_once('=')).map(|(_, v)| v)
}

/// What lies under the pointer in an open dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogHit {
    /// A button's id.
    Button(String),
    /// The line of `input`.
    Input,
    /// A field's index.
    Field(usize),
    /// A tick box's index.
    Tick(usize),
    /// A page's tab.
    Page(usize),
    /// A part of the page shown: (row, column).
    Part(usize, usize),
}

/// Where everything is in a dialog (see [`Dialog::layout`]).
#[derive(Debug, Clone, Default)]
pub struct DialogLayout {
    pub card: Rect,
    pub input: Option<Rect>,
    /// Each field: its label's place and its box.
    pub fields: Vec<(Rect, Rect)>,
    /// Each tick: its whole row (box and words).
    pub ticks: Vec<Rect>,
    pub buttons: Vec<Rect>,
    /// The pages' tabs (none for one page).
    pub tabs: Vec<Rect>,
    /// The parts of the page shown, row by row.
    pub parts: Vec<Vec<PartRects>>,
    /// The × at the top right, when the window can be cancelled: it answers as the cancel button.
    pub close: Option<Rect>,
}

const W: i32 = 440;
const PAD: i32 = 22;
const BUTTON_H: i32 = 34;
const TICK_H: i32 = 28;
/// The × at a window's top right: its side, and its room from the card's edges.
const CLOSE: i32 = 30;
const CLOSE_IN: i32 = 12;

impl Dialog {
    /// A message with one OK (alert).
    pub fn alert(title: &str, message: &str, ok: &str) -> Dialog {
        Dialog { title: title.into(), message: message.into(), buttons: vec![("ok".into(), ok.into())], cancel: Some(0), ..Dialog::default() }
    }
    /// A question with Cancel and OK (confirm).
    pub fn confirm(title: &str, message: &str, cancel: &str, ok: &str) -> Dialog {
        Dialog { title: title.into(), message: message.into(), buttons: vec![("cancel".into(), cancel.into()), ("ok".into(), ok.into())], cancel: Some(0), ..Dialog::default() }
    }
    /// A question with a line to type (prompt).
    pub fn prompt(title: &str, message: &str, value: &str, cancel: &str, ok: &str) -> Dialog {
        let mut input = Edit::new(value);
        input.select_all();
        Dialog { input: Some(input), ..Dialog::confirm(title, message, cancel, ok) }
    }

    /// The main button's id (Enter).
    pub fn main_id(&self) -> Option<&str> {
        self.buttons.last().map(|(id, _)| id.as_str())
    }
    /// The cancel button's id (Escape).
    pub fn cancel_id(&self) -> Option<&str> {
        self.cancel.and_then(|i| self.buttons.get(i)).map(|(id, _)| id.as_str())
    }

    /// The card's width in `area`: 440 (or the width asked), less in a window narrower than that.
    /// How far the title and words stand right of the picture (0: none).
    fn beside(&self) -> i32 {
        self.picture.as_ref().filter(|pic| pic.w <= PICTURE && pic.h <= PICTURE && pic.w > 0).map_or(0, |pic| pic.w as i32 + 12)
    }

    fn card_width(&self, area: Rect) -> i32 {
        let want = if self.width > 0 { self.width } else { W };
        want.min((area.w - 16).max(area.w.min(160)))
    }

    /// The tabs' row and the tallest page (the card keeps one size as the pages change, as Word's).
    fn pages_height(&self, inner: i32) -> i32 {
        if self.pages.is_empty() {
            return 0;
        }
        let tabs = if self.pages.len() > 1 { parts::TABS + 10 } else { 0 };
        tabs + self.pages.iter().map(|pg| parts::page_height(pg, inner)).max().unwrap_or(0) + 12
    }

    /// The message's lines in the box (wrapped between words).
    fn lines(&self, p: &mut dyn Painter, w: i32) -> Vec<String> {
        let inner = (w - 2 * PAD - self.beside()).max(40) as f32;
        let mut out = Vec::new();
        // no message, no line: a window of fields starts under its title (the look survey of phai-office,
        // 2026-12-12: 45 px between the title and the first part, an empty line's)
        if self.message.trim().is_empty() {
            return out;
        }
        for (s, e) in edit::wrap(p, &self.message, 13.0, inner) {
            out.push(self.message[s..e].to_string());
        }
        // a page may say a great deal: at most 12 lines, the rest cut
        if out.len() > 12 {
            out.truncate(12);
            out.push("…".into());
        }
        out
    }

    /// The edit with the keyboard: the focused field, else `input`.
    pub fn focused_mut(&mut self) -> Option<&mut Edit> {
        if self.fields.is_empty() {
            self.input.as_mut()
        } else {
            let i = self.focus.min(self.fields.len() - 1);
            self.fields.get_mut(i).map(|(_, e)| e)
        }
    }

    /// Tab (or, `back`, Shift+Tab): the keyboard moves to the next field, round at the ends.
    /// False when there is nothing to move between.
    pub fn focus_step(&mut self, back: bool) -> bool {
        let n = self.fields.len();
        if n < 2 {
            return false;
        }
        let at = self.focus.min(n - 1);
        self.focus = if back { (at + n - 1) % n } else { (at + 1) % n };
        self.fields[self.focus].1.select_all();
        true
    }

    /// Turns tick `i`; its new state (None: no such tick). A round choice is chosen (and the
    /// others of its group not); chosen again it stays.
    pub fn toggle(&mut self, i: usize) -> Option<bool> {
        let id = self.ticks.get(i)?.0.clone();
        if let Some(group) = radio_group(&id) {
            for (j, t) in self.ticks.iter_mut().enumerate() {
                if radio_group(&t.0) == Some(group) {
                    t.2 = j == i;
                }
            }
            return Some(true);
        }
        let t = self.ticks.get_mut(i)?;
        t.2 = !t.2;
        Some(t.2)
    }

    /// What was typed in each field, in order.
    pub fn texts(&self) -> Vec<String> {
        self.fields.iter().map(|(_, e)| e.text.clone()).collect()
    }

    /// Each tick's (id, ticked).
    pub fn tick_states(&self) -> Vec<(String, bool)> {
        self.ticks.iter().map(|(id, _, on)| (id.clone(), *on)).collect()
    }

    /// Where the box, its lines to type, its ticks and its buttons are in `area`. The box grows to
    /// fit what it holds; a window too low for it gets the labels beside the lines (a tighter
    /// pitch), and the box lifted so its buttons stay in the window.
    pub fn layout(&self, p: &mut dyn Painter, area: Rect) -> DialogLayout {
        let w = self.card_width(area);
        let lines = self.lines(p, w).len() as i32;
        // never shorter than the picture beside the words
        let tall = self.picture.as_ref().filter(|_| self.beside() > 0).map_or(0, |pic| pic.h as i32 + 6);
        let head = (PAD + 30 + lines * 22).max(PAD + tall);
        let pages_h = self.pages_height(w - 2 * PAD);
        let line_h = 34;
        // many ticks in a low window: two to a row
        let tick_rows = |compact: bool| if compact && self.ticks.len() > 4 { self.ticks.len().div_ceil(2) } else { self.ticks.len() } as i32;
        let full = |compact: bool| {
            let mut h = head + pages_h;
            if self.input.is_some() {
                h += 40;
            }
            h += self.fields.len() as i32 * if compact { line_h + 6 } else { 18 + line_h + 8 };
            h += tick_rows(compact) * TICK_H;
            h + BUTTON_H + 2 * PAD
        };
        let compact = full(false) > area.h - 8;
        let h = full(compact);
        let two = tick_rows(compact) < self.ticks.len() as i32;
        let x = area.x + (area.w - w) / 2;
        let mut y = (area.y + self.top.max(8)).min(area.bottom() - h).max(area.y);
        if let Some(z) = self.dodge.filter(|z| z.w > 0 && z.h > 0 && y < z.bottom() && z.y < y + h) {
            let (below, above) = (z.bottom() + 16, z.y - 16 - h);
            if below + h <= area.bottom() {
                y = below;
            } else if above >= area.y {
                y = above;
            }
        }
        let card = Rect::new(x, y, w, h);
        let inner = w - 2 * PAD;
        let mut cy = y + head + 4;
        let mut tabs = Vec::new();
        let mut part_rects = Vec::new();
        if !self.pages.is_empty() {
            let mut py = cy;
            if self.pages.len() > 1 {
                // the tabs: as wide as their words, left to right, squeezed when they do not fit
                let ws: Vec<i32> = self.pages.iter().map(|pg| p.width(&pg.title, 13.0, false) as i32 + 28).collect();
                let total: i32 = ws.iter().sum::<i32>() + 4 * (ws.len() as i32 - 1);
                let k = if total > inner { inner as f32 / total as f32 } else { 1.0 };
                let mut tx = x + PAD;
                for tw in ws {
                    let tw = ((tw as f32 * k) as i32).max(16);
                    tabs.push(Rect::new(tx, py, tw, parts::TABS));
                    tx += tw + 4;
                }
                py += parts::TABS + 10;
            }
            if let Some(pg) = self.pages.get(self.page.min(self.pages.len() - 1)) {
                part_rects = parts::page_layout(pg, x + PAD, py, inner).0;
            }
            cy += pages_h;
        }
        let input = self.input.as_ref().map(|_| {
            let r = Rect::new(x + PAD, cy, inner, line_h);
            cy += 40;
            r
        });
        let mut fields = Vec::new();
        for _ in &self.fields {
            if compact {
                let lw = (inner / 3).max(40);
                fields.push((Rect::new(x + PAD, cy, lw, line_h), Rect::new(x + PAD + lw + 6, cy, (inner - lw - 6).max(20), line_h)));
                cy += line_h + 6;
            } else {
                fields.push((Rect::new(x + PAD, cy, inner, 18), Rect::new(x + PAD, cy + 18, inner, line_h)));
                cy += 18 + line_h + 8;
            }
        }
        let mut ticks = Vec::new();
        if two {
            let half = (inner - 8) / 2;
            let rows = tick_rows(compact) as usize;
            for i in 0..self.ticks.len() {
                let (col, row) = (i / rows, i % rows);
                ticks.push(Rect::new(x + PAD + col as i32 * (half + 8), cy + row as i32 * TICK_H, half, TICK_H));
            }
        } else {
            for _ in &self.ticks {
                ticks.push(Rect::new(x + PAD, cy, inner, TICK_H));
                cy += TICK_H;
            }
        }
        let mut buttons = Vec::new();
        let n = self.buttons.len() as i32;
        // a window too narrow for them all: each gets an equal share
        let cap = if n > 0 { ((inner - 8 * (n - 1)) / n).max(20) } else { inner };
        let mut bx = card.right() - PAD;
        for (_, words) in self.buttons.iter().rev() {
            let bw = (p.width(words, 13.0, false) as i32 + 32).max(84).min(cap.max(20));
            bx -= bw;
            buttons.push(Rect::new(bx, card.bottom() - PAD - BUTTON_H, bw, BUTTON_H));
            bx -= 8;
        }
        buttons.reverse();
        let close = self.cancel_id().map(|_| Rect::new(card.right() - CLOSE_IN - CLOSE, card.y + CLOSE_IN, CLOSE, CLOSE));
        DialogLayout { card, input, fields, ticks, buttons, tabs, parts: part_rects, close }
    }

    /// Where the box, its line to type and its buttons are in `area`.
    pub fn places(&self, p: &mut dyn Painter, area: Rect) -> (Rect, Option<Rect>, Vec<Rect>) {
        let l = self.layout(p, area);
        (l.card, l.input, l.buttons)
    }

    /// The button at (x, y), if any.
    pub fn hit(&self, p: &mut dyn Painter, area: Rect, x: i32, y: i32) -> Option<String> {
        match self.hit_part(p, area, x, y) {
            Some(DialogHit::Button(id)) => Some(id),
            _ => None,
        }
    }

    /// What is at (x, y): a button, the line of `input`, a field, a tick box.
    pub fn hit_part(&self, p: &mut dyn Painter, area: Rect, x: i32, y: i32) -> Option<DialogHit> {
        let l = self.layout(p, area);
        if let (Some(r), Some(id)) = (l.close, self.cancel_id()) {
            if r.contains(x, y) {
                return Some(DialogHit::Button(id.to_string()));
            }
        }
        if let Some((id, _)) = self.buttons.iter().zip(&l.buttons).find(|(_, r)| r.contains(x, y)) {
            return Some(DialogHit::Button(id.0.clone()));
        }
        if l.input.is_some_and(|r| r.contains(x, y)) {
            return Some(DialogHit::Input);
        }
        if let Some(i) = l.fields.iter().position(|(lab, r)| r.contains(x, y) || lab.contains(x, y)) {
            return Some(DialogHit::Field(i));
        }
        if let Some(i) = l.tabs.iter().position(|r| r.contains(x, y)) {
            return Some(DialogHit::Page(i));
        }
        for (ri, row) in l.parts.iter().enumerate() {
            for (ci, r) in row.iter().enumerate() {
                if r.body.contains(x, y) || r.label.contains(x, y) || r.up.is_some_and(|a| a.contains(x, y)) || r.down.is_some_and(|a| a.contains(x, y)) || r.rows.is_some_and(|a| a.contains(x, y)) {
                    return Some(DialogHit::Part(ri, ci));
                }
            }
        }
        l.ticks.iter().position(|r| r.contains(x, y)).map(DialogHit::Tick)
    }
}

impl Dialog {
    /// A full settings window: `pages` of parts, `width` wide (0: 440), with Cancel and OK.
    pub fn with_pages(title: &str, pages: Vec<Page>, width: i32, cancel: &str, ok: &str) -> Dialog {
        let mut d = Dialog { pages, width, ..Dialog::confirm(title, "", cancel, ok) };
        d.part_focus = d.focusable().first().copied();
        d
    }

    /// Every part of every page, with its page.
    fn all_parts(&self) -> impl Iterator<Item = &parts::Part> {
        self.pages.iter().flat_map(|pg| pg.rows.iter().flatten())
    }

    fn all_parts_mut(&mut self) -> impl Iterator<Item = &mut parts::Part> {
        self.pages.iter_mut().flat_map(|pg| pg.rows.iter_mut().flatten())
    }

    /// The part named `id` on any page.
    pub fn part(&self, id: &str) -> Option<&parts::Part> {
        self.all_parts().find(|p| p.id == id)
    }

    /// The part named `id` on any page, to change.
    pub fn part_mut(&mut self, id: &str) -> Option<&mut parts::Part> {
        self.pages.iter_mut().flat_map(|pg| pg.rows.iter_mut().flatten()).find(|p| p.id == id)
    }

    /// The words of part `id`: a line typed, a number box's words, a choice's item, a list's line.
    pub fn text_of(&self, id: &str) -> Option<String> {
        match &self.part(id)?.kind {
            PartKind::Text(e) => Some(e.text.clone()),
            PartKind::Number(n) => Some(n.edit.text.clone()),
            PartKind::Choice(c) => c.chosen_item().map(str::to_string),
            PartKind::List(l) => Some(l.typed.text.clone()),
            _ => None,
        }
    }

    /// A number box's number (None: empty or not a number).
    pub fn number(&self, id: &str) -> Option<f64> {
        match &self.part(id)?.kind {
            PartKind::Number(n) => n.value(),
            PartKind::Text(e) => parts::leading_number(&e.text),
            PartKind::List(l) => parts::leading_number(&l.typed.text),
            _ => None,
        }
    }

    /// Whether tick `id` is ticked (false while it is mixed: [`Dialog::mixed`]).
    pub fn ticked(&self, id: &str) -> Option<bool> {
        match self.part(id)?.kind {
            PartKind::Tick(on) => Some(on),
            _ => None,
        }
    }

    /// Whether tick `id` is mixed still ([`Part::mixed`]): what it stands for is left as it is.
    pub fn mixed(&self, id: &str) -> bool {
        self.part(id).is_some_and(|p| p.mixed == Some(true))
    }

    /// The value chosen among the round choices of `group` (parts whose id is `group=value`).
    pub fn choice_of(&self, group: &str) -> Option<String> {
        self.all_parts().find(|p| matches!(p.kind, PartKind::Tick(true)) && radio_group(&p.id) == Some(group)).and_then(|p| p.id.split_once('=')).map(|(_, v)| v.to_string())
    }

    /// The index chosen in a choice or a list.
    pub fn chosen(&self, id: &str) -> Option<usize> {
        match &self.part(id)?.kind {
            PartKind::Choice(c) => c.chosen,
            PartKind::List(l) => l.combo.chosen,
            _ => None,
        }
    }

    /// A colour button's colour: Some(None) for automatic.
    pub fn colour(&self, id: &str) -> Option<Option<Rgb>> {
        match &self.part(id)?.kind {
            PartKind::Colour(c) => Some(c.value),
            _ => None,
        }
    }

    // ---- what a window designed in Studio (`[[dialog]]` in a `.phf`, `dialog_<name>()`) is filled with as it
    // opens: the document's values now. Lifted from ตารางไผ่'s จัดรูปแบบเซลล์ (phai-office plong/cellformat.rs,
    // 2026-12-13, เอกสารไผ่'s session), so every program fills its windows the same way. A part not there, or of
    // another kind, is left as it is (a window changed in Studio never makes the program panic).

    /// A tick on or off; a round choice's tick (`group=value`) on turns the others of its group off.
    pub fn set_tick(&mut self, id: &str, on: bool) {
        if on {
            if let Some(g) = radio_group(id).map(str::to_string) {
                for p in self.all_parts_mut() {
                    if radio_group(&p.id) == Some(g.as_str()) && matches!(p.kind, PartKind::Tick(_)) {
                        p.kind = PartKind::Tick(false);
                    }
                }
            }
        }
        if let Some(p) = self.part_mut(id).filter(|p| matches!(p.kind, PartKind::Tick(_))) {
            p.kind = PartKind::Tick(on);
            // a tick of three states stays one, now on or off
            if p.mixed.is_some() {
                p.mixed = Some(false);
            }
        }
    }

    /// A round choice of `group` (ticks `group=value`) set to `value`; a value not among them: none on.
    pub fn set_choice_of(&mut self, group: &str, value: &str) {
        for p in self.all_parts_mut() {
            if radio_group(&p.id) == Some(group) && matches!(p.kind, PartKind::Tick(_)) {
                let on = p.id.split_once('=').is_some_and(|(_, v)| v == value);
                p.kind = PartKind::Tick(on);
            }
        }
    }

    /// A drop-down's or a list's row `i` chosen (past the end: the last); a list shows it in the middle of its rows.
    pub fn set_choice(&mut self, id: &str, i: usize) {
        if let Some(p) = self.part_mut(id) {
            match &mut p.kind {
                PartKind::Choice(c) => c.chosen = Some(i.min(c.items.len().saturating_sub(1))),
                PartKind::List(l) => l.choose_centred(i),
                _ => {}
            }
        }
    }

    /// A drop-down's or a list's rows given (the program's own: styles, languages, files), `chosen` chosen.
    pub fn set_items(&mut self, id: &str, items: Vec<String>, chosen: Option<usize>) {
        match self.part_mut(id).map(|p| &mut p.kind) {
            Some(PartKind::Choice(c)) => {
                c.chosen = chosen.filter(|i| *i < items.len());
                c.items = items;
            }
            // a list: its rows, the one chosen (nothing typed: its box shows the row)
            Some(PartKind::List(l)) => {
                l.combo.chosen = chosen.filter(|i| *i < items.len());
                l.typed = Edit::new(l.combo.chosen.map(|i| items[i].as_str()).unwrap_or(""));
                l.combo.items = items;
            }
            _ => {}
        }
    }

    /// A number box's value (kept in its bounds, written in its digits).
    pub fn set_number(&mut self, id: &str, v: f64) {
        if let Some(PartKind::Number(n)) = self.part_mut(id).map(|p| &mut p.kind) {
            n.set(v);
        }
    }

    /// The words of a text box, of a number box (as typed: "อัตโนมัติ", ""), of a list's box, or of a heading, a
    /// line of words given an id (`Part::named`) or a button.
    pub fn set_text(&mut self, id: &str, t: &str) {
        if let Some(p) = self.part_mut(id) {
            match &mut p.kind {
                PartKind::Text(e) => *e = Edit::new(t),
                PartKind::Number(n) => n.edit = Edit::new(t),
                // a heading's, a line's, a button's words (เพิ่มเติม >> becoming << น้อยลง)
                PartKind::Heading | PartKind::Words | PartKind::Button => p.label = t.to_string(),
                PartKind::List(l) => {
                    l.typed = Edit::new(t);
                    l.follow_typed();
                }
                _ => {}
            }
        }
    }

    /// A colour button's colour (None: automatic).
    pub fn set_colour(&mut self, id: &str, c: Option<Rgb>) {
        if let Some(PartKind::Colour(k)) = self.part_mut(id).map(|p| &mut p.kind) {
            k.value = c;
        }
    }

    /// A list's rows given (a font list: the machine's names), `pick` chosen; one not there is put in.
    pub fn set_list(&mut self, id: &str, mut items: Vec<String>, pick: &str) {
        if !pick.is_empty() && !items.iter().any(|i| i.eq_ignore_ascii_case(pick)) {
            items.push(pick.to_string());
        }
        if let Some(PartKind::List(l)) = self.part_mut(id).map(|p| &mut p.kind) {
            l.combo.items = items;
            l.combo.chosen = None;
            l.typed = Edit::new(pick);
            l.follow_typed();
        }
    }

    /// A part greyed (it says, but takes nothing) or not.
    pub fn set_off(&mut self, id: &str, off: bool) {
        if let Some(p) = self.part_mut(id) {
            p.off = off;
        }
    }

    /// A tick made one of three states, shown as neither when `mixed` (the selection has both).
    pub fn set_mixed(&mut self, id: &str, mixed: bool) {
        if let Some(p) = self.part_mut(id) {
            *p = p.clone().mixed(mixed);
        }
    }

    /// A round choice's card given its picture (the program draws it from the document: a chart, a page).
    /// A drop-down's rows' pictures (each before its words, in the list and on the box: a border's line styles).
    pub fn set_pictures(&mut self, id: &str, pics: Vec<crate::Picture>) {
        if let Some(PartKind::Choice(c)) = self.part_mut(id).map(|p| &mut p.kind) {
            c.pictures = pics;
        }
    }

    pub fn set_picture(&mut self, id: &str, pic: crate::Picture) {
        if let Some(p) = self.part_mut(id).filter(|p| matches!(p.kind, PartKind::Tick(_))) {
            *p = p.clone().picture(pic);
        }
    }

    /// A part shown or not (WinForms' Visible): hidden it takes no room, no keys, no clicks; a row of none
    /// shown takes no height. A part focused that is hidden gives the keys to the first part shown that takes them.
    pub fn set_shown(&mut self, id: &str, shown: bool) {
        if let Some(p) = self.part_mut(id) {
            p.hidden = !shown;
        }
        if !shown && self.part_focus.is_some_and(|f| !self.focusable().contains(&f)) {
            self.part_focus = self.focusable().first().copied();
        }
    }

    /// A page's title (its tab) by its place.
    pub fn set_page_title(&mut self, i: usize, title: &str) {
        if let Some(pg) = self.pages.get_mut(i) {
            pg.title = title.to_string();
        }
    }

    /// The keyboard given to part `id` (its page shown), its words chosen so typing replaces them, as a window
    /// that asks one thing opens (แทรกลิงก์ with words chosen asks the address). False: no such part, or one that
    /// takes no keys (the focus stays where it was).
    pub fn focus_on(&mut self, id: &str) -> bool {
        for (pi, pg) in self.pages.iter().enumerate() {
            for (ri, row) in pg.rows.iter().enumerate() {
                for (ci, part) in row.iter().enumerate() {
                    if part.id == id && part.takes_keys() {
                        self.page = pi;
                        self.part_focus = Some((ri, ci));
                        match &mut self.pages[pi].rows[ri][ci].kind {
                            PartKind::Text(e) => e.select_all(),
                            PartKind::Number(n) => n.edit.select_all(),
                            PartKind::List(l) => l.typed.select_all(),
                            _ => {}
                        }
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The parts Tab stops on, on the page shown, in reading order.
    fn focusable(&self) -> Vec<(usize, usize)> {
        let Some(pg) = self.pages.get(self.page) else { return Vec::new() };
        let mut v = Vec::new();
        for (ri, row) in pg.rows.iter().enumerate() {
            for (ci, part) in row.iter().enumerate() {
                if part.takes_keys() {
                    v.push((ri, ci));
                }
            }
        }
        v
    }

    fn part_at_mut(&mut self, at: (usize, usize)) -> Option<&mut parts::Part> {
        self.pages.get_mut(self.page)?.rows.get_mut(at.0)?.get_mut(at.1)
    }

    /// Closes every open list and palette; true when one was open.
    fn close_open(&mut self) -> bool {
        let mut was = false;
        for part in self.pages.iter_mut().flat_map(|pg| pg.rows.iter_mut().flatten()) {
            match &mut part.kind {
                PartKind::Choice(c) if c.open => {
                    c.close();
                    was = true;
                }
                PartKind::Colour(c) if c.open => {
                    c.open = false;
                    was = true;
                }
                _ => {}
            }
        }
        was
    }

    /// Shows page `i` (its first part takes the keyboard).
    pub fn show_page(&mut self, i: usize) {
        if i < self.pages.len() {
            self.close_open();
            self.page = i;
            self.part_focus = self.focusable().first().copied();
        }
    }

    /// A press of the main button at (x, y) in `area`: a button answers, a field or a part takes
    /// the keyboard, a tick turns, a tab shows its page, a number's arrow steps, a choice or a
    /// colour opens its list, a row of a list or a swatch is chosen. A press outside an open list
    /// closes it (and does nothing else).
    pub fn press(&mut self, p: &mut dyn Painter, area: Rect, x: i32, y: i32) -> DialogPress {
        let l = self.layout(p, area);
        // an open list or palette first: it lies over everything
        if let Some(pg) = self.pages.get_mut(self.page) {
            for (row, rr) in pg.rows.iter_mut().zip(&l.parts) {
                for (part, r) in row.iter_mut().zip(rr) {
                    match &mut part.kind {
                        PartKind::Choice(c) if c.open => {
                            let lr = crate::combo::list_rect(r.body, c, area);
                            if let Some(i) = crate::combo::hit(lr, c, x, y) {
                                c.chosen = Some(i);
                                c.close();
                                return DialogPress::Changed(part.id.clone());
                            }
                            c.close();
                            if lr.contains(x, y) {
                                return DialogPress::Nothing;
                            }
                            return DialogPress::Nothing;
                        }
                        PartKind::Colour(c) if c.open => {
                            let has_auto = !c.auto.is_empty();
                            let lr = parts::palette_rect(r.body, has_auto, area);
                            c.open = false;
                            if let Some((_, v)) = parts::palette_cells(lr, has_auto).into_iter().find(|(cr, _)| cr.contains(x, y)) {
                                c.value = v;
                                return DialogPress::Changed(part.id.clone());
                            }
                            return DialogPress::Nothing;
                        }
                        _ => {}
                    }
                }
            }
        }
        match self.hit_part(p, area, x, y) {
            Some(DialogHit::Button(id)) => DialogPress::Answer(id),
            Some(DialogHit::Field(i)) => {
                if let Some((_, r)) = l.fields.get(i) {
                    self.focus = i;
                    self.part_focus = None;
                    if let Some((_, e)) = self.fields.get_mut(i) {
                        edit::click(p, e, *r, 10, true, x, y);
                    }
                }
                DialogPress::Nothing
            }
            Some(DialogHit::Input) => {
                if let (Some(r), Some(e)) = (l.input, self.input.as_mut()) {
                    edit::click(p, e, r, 10, true, x, y);
                }
                DialogPress::Nothing
            }
            Some(DialogHit::Tick(i)) => {
                self.toggle(i);
                DialogPress::Changed(self.ticks.get(i).map(|t| t.0.clone()).unwrap_or_default())
            }
            Some(DialogHit::Page(i)) => {
                self.show_page(i);
                DialogPress::Nothing
            }
            Some(DialogHit::Part(ri, ci)) => {
                let Some(r) = l.parts.get(ri).and_then(|row| row.get(ci)).copied() else { return DialogPress::Nothing };
                let page = self.page;
                let Some(part) = self.pages.get(page).and_then(|pg| pg.rows.get(ri)).and_then(|row| row.get(ci)) else { return DialogPress::Nothing };
                if part.off {
                    return DialogPress::Nothing;
                }
                let id = part.id.clone();
                let group = radio_group(&id).map(str::to_string);
                if part.takes_keys() {
                    self.part_focus = Some((ri, ci));
                }
                let part = self.part_at_mut((ri, ci)).expect("the part pressed");
                let did = match &mut part.kind {
                    PartKind::Text(e) => {
                        edit::click(p, e, r.body, 10, true, x, y);
                        DialogPress::Nothing
                    }
                    PartKind::Number(n) => {
                        if r.up.is_some_and(|a| a.contains(x, y)) {
                            n.step_by(1);
                            DialogPress::Changed(id)
                        } else if r.down.is_some_and(|a| a.contains(x, y)) {
                            n.step_by(-1);
                            DialogPress::Changed(id)
                        } else {
                            edit::click(p, &mut n.edit, r.body, 10, true, x, y);
                            DialogPress::Nothing
                        }
                    }
                    PartKind::Choice(c) => {
                        if r.body.contains(x, y) {
                            c.open();
                        }
                        DialogPress::Nothing
                    }
                    PartKind::Colour(c) => {
                        if r.body.contains(x, y) {
                            c.open = true;
                        }
                        DialogPress::Nothing
                    }
                    PartKind::List(lb) => match r.rows.filter(|b| b.contains(x, y)) {
                        Some(b) => {
                            let i = lb.combo.top + ((y - b.y - 2).max(0) / parts::LIST_ROW) as usize;
                            if i < lb.combo.items.len() && i < lb.combo.top + lb.rows {
                                // on a row's tick box: it turns too
                                if !(x < b.x + 2 + parts::LIST_TICK && lb.toggle(i)) {
                                    lb.choose(i);
                                }
                                DialogPress::Changed(id)
                            } else {
                                DialogPress::Nothing
                            }
                        }
                        None => {
                            edit::click(p, &mut lb.typed, r.body, 10, true, x, y);
                            DialogPress::Nothing
                        }
                    },
                    PartKind::Tick(on) => {
                        parts::Part::turn_tick(on, &mut part.mixed, group.is_some());
                        DialogPress::Changed(id.clone())
                    }
                    PartKind::Button => DialogPress::Pressed(id),
                    PartKind::Own(_) if r.body.contains(x, y) => {
                        self.own_at = Some((x - r.body.x, y - r.body.y));
                        DialogPress::Pressed(id)
                    }
                    PartKind::Heading | PartKind::Words | PartKind::Own(_) => DialogPress::Nothing,
                };
                // a round choice takes the choice from the others of its group, on every page
                if let (Some(g), DialogPress::Changed(id)) = (group, &did) {
                    for other in self.pages.iter_mut().flat_map(|pg| pg.rows.iter_mut().flatten()) {
                        if other.id != *id && radio_group(&other.id) == Some(g.as_str()) {
                            if let PartKind::Tick(on) = &mut other.kind {
                                *on = false;
                            }
                        }
                    }
                }
                did
            }
            None => DialogPress::Nothing,
        }
    }

    /// A key: Enter the main button (or the lit row of an open list, or a button part with the
    /// keyboard), Escape closes an open list, else the cancel button; Tab and Shift+Tab move
    /// between the fields or the parts; PageDown and PageUp show the next and previous page; ↑ ↓
    /// step a number, move a choice or a list; a space turns a tick; other keys are typed in the
    /// box with the keyboard.
    pub fn key(&mut self, p: &mut dyn Painter, k: DialogKey) -> DialogPress {
        use crate::EditKey as E;
        if self.pages.is_empty() {
            return match k {
                DialogKey::Edit(E::Enter) => DialogPress::Answer(self.main_id().unwrap_or("ok").to_string()),
                DialogKey::Escape => self.cancel_id().map(|c| DialogPress::Answer(c.to_string())).unwrap_or(DialogPress::Nothing),
                DialogKey::Tab | DialogKey::BackTab => {
                    self.focus_step(k == DialogKey::BackTab);
                    DialogPress::Nothing
                }
                DialogKey::Edit(ek) => {
                    if let Some(e) = self.focused_mut() {
                        edit::key(p, e, ek, true, 15.0, 380.0);
                    }
                    DialogPress::Nothing
                }
                _ => DialogPress::Nothing,
            };
        }
        // an open choice takes the arrows and Enter; Escape closes it
        if let Some(at) = self.part_focus {
            if let Some(part) = self.part_at_mut(at) {
                let id = part.id.clone();
                if let PartKind::Choice(c) = &mut part.kind {
                    if c.open {
                        return match k {
                            DialogKey::Escape => {
                                c.close();
                                DialogPress::Nothing
                            }
                            DialogKey::Edit(ek) => match crate::combo::key(c, ek) {
                                crate::combo::KeyDid::Chose(_) => DialogPress::Changed(id),
                                _ => DialogPress::Nothing,
                            },
                            _ => {
                                c.close();
                                DialogPress::Nothing
                            }
                        };
                    }
                }
            }
        }
        if self.close_open() && matches!(k, DialogKey::Escape | DialogKey::Edit(E::Enter)) {
            return DialogPress::Nothing;
        }
        match k {
            DialogKey::Escape => return self.cancel_id().map(|c| DialogPress::Answer(c.to_string())).unwrap_or(DialogPress::Nothing),
            DialogKey::Tab | DialogKey::BackTab => {
                let f = self.focusable();
                if !f.is_empty() {
                    let at = self.part_focus.and_then(|a| f.iter().position(|&x| x == a));
                    let n = f.len();
                    let i = match (at, k == DialogKey::BackTab) {
                        (None, false) => 0,
                        (None, true) => n - 1,
                        (Some(i), false) => (i + 1) % n,
                        (Some(i), true) => (i + n - 1) % n,
                    };
                    self.part_focus = Some(f[i]);
                    if let Some(part) = self.part_at_mut(f[i]) {
                        match &mut part.kind {
                            PartKind::Text(e) => e.select_all(),
                            PartKind::Number(nb) => nb.edit.select_all(),
                            PartKind::List(lb) => lb.typed.select_all(),
                            _ => {}
                        }
                    }
                }
                return DialogPress::Nothing;
            }
            DialogKey::PageDown | DialogKey::PageUp => {
                let n = self.pages.len();
                if n > 1 {
                    self.show_page(if k == DialogKey::PageDown { (self.page + 1) % n } else { (self.page + n - 1) % n });
                }
                return DialogPress::Nothing;
            }
            DialogKey::Edit(_) => {}
        }
        let DialogKey::Edit(ek) = k else { return DialogPress::Nothing };
        let Some(at) = self.part_focus else {
            return if ek == E::Enter { DialogPress::Answer(self.main_id().unwrap_or("ok").to_string()) } else { DialogPress::Nothing };
        };
        let main = self.main_id().unwrap_or("ok").to_string();
        let Some(part) = self.part_at_mut(at) else { return DialogPress::Nothing };
        let id = part.id.clone();
        let round = radio_group(&id).map(str::to_string);
        let did = match (&mut part.kind, ek) {
            (PartKind::Button, E::Enter | E::Char(' ')) => DialogPress::Pressed(id),
            (_, E::Enter) => DialogPress::Answer(main),
            (PartKind::Text(e), ek) => {
                let before = e.text.clone();
                edit::key(p, e, ek, true, 15.0, 380.0);
                if e.text != before { DialogPress::Changed(id) } else { DialogPress::Nothing }
            }
            (PartKind::Number(n), E::Up) => {
                n.step_by(1);
                DialogPress::Changed(id)
            }
            (PartKind::Number(n), E::Down) => {
                n.step_by(-1);
                DialogPress::Changed(id)
            }
            (PartKind::Number(n), ek) => {
                let before = n.edit.text.clone();
                edit::key(p, &mut n.edit, ek, true, 15.0, 380.0);
                if n.edit.text != before { DialogPress::Changed(id) } else { DialogPress::Nothing }
            }
            (PartKind::Choice(c), ek) => match crate::combo::key(c, ek) {
                crate::combo::KeyDid::Chose(_) => DialogPress::Changed(id),
                _ => DialogPress::Nothing,
            },
            (PartKind::List(lb), E::Up | E::Down | E::Home | E::End) => {
                let last = lb.combo.items.len().saturating_sub(1);
                let now = lb.combo.chosen;
                let to = match (ek, now) {
                    (E::Home, _) | (E::Down, None) | (E::Up, None) => 0,
                    (E::End, _) => last,
                    (E::Down, Some(i)) => (i + 1).min(last),
                    (E::Up, Some(i)) => i.saturating_sub(1),
                    _ => 0,
                };
                if lb.combo.items.is_empty() || now == Some(to) {
                    DialogPress::Nothing
                } else {
                    lb.choose(to);
                    DialogPress::Changed(id)
                }
            }
            // Space turns the chosen row's tick, in a list that has them
            (PartKind::List(lb), E::Char(' ')) if !lb.ticks.is_empty() => {
                let chosen = lb.combo.chosen;
                if chosen.is_some_and(|i| lb.toggle(i)) {
                    DialogPress::Changed(id)
                } else {
                    DialogPress::Nothing
                }
            }
            (PartKind::List(lb), ek) => {
                let before = lb.typed.text.clone();
                edit::key(p, &mut lb.typed, ek, true, 15.0, 380.0);
                if lb.typed.text != before {
                    lb.follow_typed();
                    DialogPress::Changed(id)
                } else {
                    DialogPress::Nothing
                }
            }
            (PartKind::Colour(c), E::Down) => {
                c.open = true;
                DialogPress::Nothing
            }
            (PartKind::Tick(on), E::Char(' ')) => {
                parts::Part::turn_tick(on, &mut part.mixed, round.is_some());
                DialogPress::Changed(id)
            }
            _ => DialogPress::Nothing,
        };
        if let (Some(g), DialogPress::Changed(id)) = (round, &did) {
            for other in self.pages.iter_mut().flat_map(|pg| pg.rows.iter_mut().flatten()) {
                if other.id != *id && radio_group(&other.id) == Some(g.as_str()) {
                    if let PartKind::Tick(on) = &mut other.kind {
                        *on = false;
                    }
                }
            }
        }
        did
    }

    /// The wheel at (x, y), `notches` down (negative up): an open choice's list or a list part
    /// under the pointer scrolls (three rows a notch). True when something scrolled.
    pub fn wheel(&mut self, p: &mut dyn Painter, area: Rect, x: i32, y: i32, notches: i32) -> bool {
        let l = self.layout(p, area);
        let Some(pg) = self.pages.get_mut(self.page) else { return false };
        for (row, rr) in pg.rows.iter_mut().zip(&l.parts) {
            for (part, r) in row.iter_mut().zip(rr) {
                match &mut part.kind {
                    PartKind::Choice(c) if c.open && crate::combo::list_rect(r.body, c, area).contains(x, y) => {
                        c.scroll(notches * 3);
                        return true;
                    }
                    PartKind::List(lb) if r.rows.is_some_and(|b| b.contains(x, y)) => {
                        lb.scroll(notches * 3);
                        return true;
                    }
                    _ => {}
                }
            }
        }
        false
    }
}

/// Draws an open dialog over the window, the window dimmed behind it; `lit(id)` lights a button.
pub fn draw(p: &mut dyn Painter, d: &Dialog, area: Rect, t: &Theme, phase: f32, lit: &dyn Fn(&str) -> f32) {
    draw_with(p, d, area, t, phase, lit, &mut |_, _, _| {});
}

/// [`draw`], the program drawing its own boxes ([`PartKind::Own`]: a preview) through `own(painter,
/// id, rect)`.
pub fn draw_with(p: &mut dyn Painter, d: &Dialog, area: Rect, t: &Theme, phase: f32, lit: &dyn Fn(&str) -> f32, own: &mut dyn FnMut(&mut dyn Painter, &str, Rect)) {
    if !d.clear {
        p.fill(area, rgba(0, 0, 0, 70));
    }
    let l = d.layout(p, area);
    let (card, input, buttons) = (l.card, l.input, l.buttons.clone());
    for (g, a) in [(8, 10u8), (5, 18), (2, 28)] {
        let s = Rect::new(card.x - g, card.y - g + 4, card.w + 2 * g, card.h + 2 * g);
        p.round(s, 13.0 + g as f32, &mut |_, _, _| rgba(0, 0, 0, a));
    }
    let (bg, rim) = (Theme::solid(t.menu), rgba(t.rim.0, t.rim.1, t.rim.2, 70));
    p.round(card, 12.0, &mut |_, _, d| if d > -1.2 { rim } else { bg });
    let beside = d.beside();
    if let Some(pic) = d.picture.as_ref().filter(|_| beside > 0) {
        p.image(&pic.rgba, pic.w, pic.h, Rect::new(card.x + PAD, card.y + PAD + 2, pic.w as i32, pic.h as i32));
    }
    let close_room = if l.close.is_some() { CLOSE + CLOSE_IN - PAD + 8 } else { 0 };
    let inner = (card.w - 2 * PAD - beside - close_room.max(0)) as f32;
    let title = fit(p, &d.title, 14.0, true, inner);
    // the × at the top right, as every window's (the look survey, 2026-12-12): lit as the cancel button is
    if let (Some(r), Some(id)) = (l.close, d.cancel_id()) {
        let k = lit(id).min(1.2);
        if k > 0.01 {
            p.round(r, 8.0, &mut |_, _, _| t.lit((30.0 * k) as u8));
        }
        let (cx, cy, h) = (r.x + r.w / 2, r.y + r.h / 2, 5);
        let ink = rgba(t.text.0, t.text.1, t.text.2, 220);
        for i in -h..=h {
            p.fill(Rect::new(cx + i, cy + i, 2, 2), ink);
            p.fill(Rect::new(cx + i, cy - i - 1, 2, 2), ink);
        }
    }
    p.text(&title, 15.0, card.x + PAD + beside, card.y + PAD + 16, t.text, false);
    for (i, line) in d.lines(p, card.w).iter().enumerate() {
        p.text(line, 13.0, card.x + PAD + beside, card.y + PAD + 30 + 16 + i as i32 * 22, t.text, false);
    }
    if let (Some(e), Some(r)) = (&d.input, input) {
        edit::draw_in(p, e, r, 10, true, d.fields.is_empty(), phase, "", t);
    }
    let focus = d.focus.min(d.fields.len().saturating_sub(1));
    for (i, ((label, e), (lab, r))) in d.fields.iter().zip(&l.fields).enumerate() {
        let words = fit(p, label, 13.0, false, lab.w as f32);
        p.text(&words, 13.0, lab.x, lab.y + (lab.h as f32 / 2.0 + 13.0 * 0.42).round() as i32, t.text, false);
        edit::draw_in(p, e, *r, 10, true, i == focus, phase, "", t);
    }
    for ((id, words, on), r) in d.ticks.iter().zip(&l.ticks) {
        parts::draw_tick(p, *r, words, *on, radio_group(id).is_some(), false, t);
    }
    // the pages' tabs, the page shown by the accent's line under it alone (a grey behind it too said it twice); then its parts
    let shown = d.page.min(d.pages.len().saturating_sub(1));
    for (i, (pg, r)) in d.pages.iter().zip(&l.tabs).enumerate() {
        if i == shown {
            p.fill(Rect::new(r.x + 8, r.bottom() - 3, r.w - 16, 3), rgba(t.accent.0, t.accent.1, t.accent.2, 255));
        }
        let words = fit(p, &pg.title, 13.0, false, (r.w - 12) as f32);
        let w = p.width(&words, 13.0, false) as i32;
        p.text(&words, 13.0, r.x + (r.w - w) / 2, r.y + (r.h as f32 / 2.0 + 13.0 * 0.42).round() as i32, if i == shown { t.text } else { t.dim }, false);
    }
    if let Some(last) = l.tabs.last() {
        let first = l.tabs[0];
        p.fill(Rect::new(first.x, last.bottom() + 1, card.right() - PAD - first.x, 1), rgba(t.rim.0, t.rim.1, t.rim.2, 70));
    }
    if let Some(pg) = d.pages.get(shown) {
        parts::draw_page(p, pg, &l.parts, d.part_focus, phase, t, own);
    }
    let last = d.buttons.len().saturating_sub(1);
    for (i, ((id, words), r)) in d.buttons.iter().zip(buttons).enumerate() {
        let k = lit(id).min(1.2);
        let main = i == last;
        let (fill, ink) = if main { (rgba(t.accent.0, t.accent.1, t.accent.2, 255), (255, 255, 255)) } else { (t.lit((20.0 + 30.0 * k) as u8), t.text) };
        let edge = if main { fill } else { rgba(t.rim.0, t.rim.1, t.rim.2, 90) };
        p.round(r, r.h as f32 / 2.0, &mut |_, _, dd| if dd > -1.2 { edge } else { fill });
        if main && k > 0.01 {
            p.round(r, r.h as f32 / 2.0, &mut |_, _, _| rgba(255, 255, 255, (40.0 * k) as u8));
        }
        let w = p.width(words, 13.0, false) as i32;
        p.text(words, 13.0, r.x + (r.w - w) / 2, r.y + (r.h as f32 / 2.0 + 13.0 * 0.42).round() as i32, ink, false);
    }
    // an open choice's list or a colour's palette, over the rest
    if let Some(pg) = d.pages.get(shown) {
        parts::draw_open(p, pg, &l.parts, area, t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A painter whose letters are 8 px wide.
    struct Mono;
    impl Painter for Mono {
        fn fill(&mut self, _: Rect, _: u32) {}
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
            self.width(s, size, b)
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            s.chars().count() as f32 * 8.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
    }

    /// A list's rows given by the program, as a drop-down's: the one chosen is what `chosen` reads; a place past the
    /// rows chooses nothing (phai-office's การกู้คืนเอกสาร, 2026-12-15).
    #[test]
    fn a_list_s_rows_given_by_the_program() {
        let mut page = Page::default();
        page.rows.push(vec![parts::Part::list("files", "ไฟล์", Vec::new(), None, 4, false)]);
        let mut d = Dialog::with_pages("กู้คืน", vec![page], 0, "ยกเลิก", "ตกลง");
        d.set_items("files", vec!["ก.docx".into(), "ข.docx".into()], Some(1));
        assert_eq!((d.chosen("files"), d.text_of("files").as_deref()), (Some(1), Some("ข.docx")));
        d.set_items("files", vec!["ค.docx".into()], Some(5));
        assert_eq!(d.chosen("files"), None);
    }

    /// The × at the top right answers as the cancel button (no window without one has it); a window with no
    /// message starts its parts under its title, not a line lower (the look survey of phai-office, 2026-12-12).
    #[test]
    fn the_close_cross_cancels_and_no_message_leaves_no_gap() {
        let mut p = Mono;
        let area = Rect::new(0, 0, 1100, 720);
        let mut d = Dialog::with_pages("ย่อหน้า", vec![Page::default()], 0, "ยกเลิก", "ตกลง");
        let l = d.layout(&mut p, area);
        let x = l.close.expect("a window that can be cancelled has its ×");
        assert!(x.right() <= l.card.right() - 8 && x.y >= l.card.y + 8 && x.y + x.h < l.card.y + 50, "{x:?} in {:?}", l.card);
        assert_eq!(d.hit(&mut p, area, x.x + x.w / 2, x.y + x.h / 2).as_deref(), Some("cancel"));
        assert!(matches!(d.press(&mut p, area, x.x + 3, x.y + 3), DialogPress::Answer(id) if id == "cancel"));
        // a window without a cancel has none
        let alert = Dialog { buttons: vec![("ok".into(), "ตกลง".into())], cancel: None, ..Dialog::alert("ก", "ข", "ตกลง") };
        assert!(alert.layout(&mut p, area).close.is_none());
        // no message: the card is a line shorter than with one
        let empty = d.layout(&mut p, area).card.h;
        d.message = "สักบรรทัด".into();
        assert_eq!(d.layout(&mut p, area).card.h, empty + 22);
        d.message = "   ".into();
        assert_eq!(d.layout(&mut p, area).card.h, empty, "spaces only are no message");
    }

    #[test]
    fn a_page_asks_and_the_buttons_answer() {
        let mut p = Mono;
        let area = Rect::new(0, 0, 1100, 720);
        let d = Dialog { top: 84, ..Dialog::confirm("th.wikipedia.org บอกว่า", "ออกจากหน้านี้ไหม", "ยกเลิก", "ตกลง") };
        let (card, input, b) = d.places(&mut p, area);
        assert_eq!((card.x, card.y, card.w), (330, 84, 440), "top middle, under the toolbar");
        assert!(input.is_none());
        assert!(b[0].right() < b[1].x && b[1].right() == card.right() - 22, "cancel, then OK at the right");
        assert_eq!(d.hit(&mut p, area, b[1].x + 5, b[1].y + 5).as_deref(), Some("ok"));
        assert_eq!(d.hit(&mut p, area, card.x + 5, card.y + 5), None);
        assert_eq!((d.main_id(), d.cancel_id()), (Some("ok"), Some("cancel")), "Enter: OK; Escape: cancel");
        let q = Dialog::prompt("a", "ชื่อ?", "ไผ่", "ยกเลิก", "ตกลง");
        assert_eq!(q.input.as_ref().unwrap().selection(), Some((0, "ไผ่".len())), "the value chosen, to type over");
        let (_, input, _) = q.places(&mut p, area);
        assert!(input.is_some());
        assert_eq!(Dialog::alert("a", "b", "ตกลง").cancel_id(), Some("ok"), "an alert: Escape closes it too");
    }

    fn find_window(n: usize) -> Dialog {
        Dialog {
            title: "แทนที่".into(),
            fields: (0..n).map(|i| (format!("ช่อง {i}"), Edit::new(format!("v{i}")))).collect(),
            ticks: vec![("case".into(), "ตรงตัวพิมพ์ใหญ่เล็ก".into(), false), ("word".into(), "ทั้งคำเท่านั้น".into(), true)],
            buttons: vec![("cancel".into(), "ยกเลิก".into()), ("go".into(), "แทนที่".into())],
            cancel: Some(0),
            ..Dialog::default()
        }
    }

    #[test]
    fn fields_and_ticks_lie_one_under_another_and_the_box_grows() {
        let mut p = Mono;
        let area = Rect::new(0, 0, 1100, 720);
        let l = find_window(2).layout(&mut p, area);
        assert_eq!(l.fields.len(), 2);
        assert!(l.fields[0].0.bottom() <= l.fields[0].1.y && l.fields[0].1.bottom() <= l.fields[1].0.y, "label, box, next label");
        assert!(l.fields[1].1.bottom() <= l.ticks[0].y && l.ticks[0].bottom() <= l.ticks[1].y && l.ticks[1].bottom() <= l.buttons[0].y);
        let small = find_window(1).layout(&mut p, area).card.h;
        let big = find_window(3).layout(&mut p, area).card.h;
        assert!(big > small, "more fields, a taller box");
        // no fields and no ticks: as it always was
        let plain = Dialog::confirm("a", "b", "ยกเลิก", "ตกลง").layout(&mut p, area);
        assert!(plain.fields.is_empty() && plain.ticks.is_empty() && plain.input.is_none());
    }

    #[test]
    fn a_list_s_row_chosen_by_the_program_is_in_the_middle() {
        let items: Vec<String> = (0..100).map(|i| format!("ฟอนต์ {i}")).collect();
        let mut d = Dialog { pages: vec![parts::Page::new("p").row(vec![parts::Part::list("f", "แบบอักษร", items, None, 8, false)])], ..Dialog::default() };
        d.set_choice("f", 50);
        let PartKind::List(l) = &d.part("f").unwrap().kind else { panic!() };
        assert_eq!((l.combo.chosen, l.combo.top), (Some(50), 46), "four rows above it");
        d.set_choice("f", 99);
        let PartKind::List(l) = &d.part("f").unwrap().kind else { panic!() };
        assert_eq!(l.combo.top, 92, "near the end: the last rows filled");
        d.set_choice("f", 1);
        let PartKind::List(l) = &d.part("f").unwrap().kind else { panic!() };
        assert_eq!(l.combo.top, 0);
    }

    #[test]
    fn a_card_moves_off_the_place_it_must_not_cover() {
        let mut p = Mono;
        let area = Rect::new(0, 0, 800, 600);
        let mut d = Dialog { title: "ค้นหา".into(), top: 60, pages: vec![parts::Page::new("p").row(vec![parts::Part::text("a", "ก", "")])], ..Dialog::default() };
        let at = d.layout(&mut p, area).card;
        // the words found under the card: it goes below them
        d.dodge = Some(Rect::new(300, at.y + 10, 80, 20));
        let below = d.layout(&mut p, area).card;
        assert!(below.y >= at.y + 30, "{at:?} {below:?}");
        // low in the window: above them
        d.dodge = Some(Rect::new(300, 560, 80, 20));
        d.top = 400;
        let c = d.layout(&mut p, area).card;
        assert!(c.bottom() <= 560, "{c:?}");
        // not under the card, or of no size: where it was
        d.top = 60;
        d.dodge = Some(Rect::new(0, 0, 0, 0));
        assert_eq!(d.layout(&mut p, area).card, at);
    }

    #[test]
    fn focus_on_gives_a_part_the_keys_with_its_words_chosen() {
        let mut d = Dialog { pages: vec![parts::Page::new("p").row(vec![parts::Part::text("a", "ก", "หนึ่ง")]).row(vec![parts::Part::text("b", "ข", "สอง")])], ..Dialog::default() };
        assert!(d.focus_on("b"));
        assert_eq!(d.part_focus, Some((1, 0)));
        assert!(!d.focus_on("none") && d.part_focus == Some((1, 0)), "no such part: the focus stays");
        d.key(&mut Mono, DialogKey::Edit(crate::EditKey::Char('x')));
        assert_eq!(d.text_of("b").as_deref(), Some("x"), "its words were chosen: typing replaced them");
        assert_eq!(d.text_of("a").as_deref(), Some("หนึ่ง"));
    }

    #[test]
    fn tab_moves_between_fields_and_clicks_focus_and_turn() {
        let mut p = Mono;
        let area = Rect::new(0, 0, 1100, 720);
        let mut d = find_window(3);
        assert!(d.focus_step(false) && d.focus == 1);
        assert_eq!(d.fields[1].1.selection(), Some((0, 2)), "the words chosen to type over");
        assert!(d.focus_step(true) && d.focus == 0);
        assert!(d.focus_step(true) && d.focus == 2, "round at the start");
        assert!(d.focus_step(false) && d.focus == 0, "round at the end");
        d.focused_mut().unwrap().text = "x".into();
        assert_eq!(d.texts(), ["x", "v1", "v2"]);
        let l = d.layout(&mut p, area);
        let at = |r: Rect| (r.x + 3, r.y + 3);
        let (x, y) = at(l.fields[2].1);
        assert_eq!(d.hit_part(&mut p, area, x, y), Some(DialogHit::Field(2)));
        let (x, y) = at(l.fields[1].0);
        assert_eq!(d.hit_part(&mut p, area, x, y), Some(DialogHit::Field(1)), "its label too");
        let (x, y) = at(l.ticks[0]);
        assert_eq!(d.hit_part(&mut p, area, x, y), Some(DialogHit::Tick(0)));
        assert_eq!(d.toggle(0), Some(true));
        assert_eq!(d.toggle(1), Some(false));
        assert_eq!(d.toggle(9), None);
        assert_eq!(d.tick_states(), [("case".to_string(), true), ("word".to_string(), false)]);
        let (x, y) = at(l.buttons[1]);
        assert_eq!(d.hit(&mut p, area, x, y).as_deref(), Some("go"));
        // one field or none: Tab has nowhere to go
        assert!(!find_window(1).focus_step(false) && !find_window(0).focus_step(true));
        // a prompt keeps its line and its keyboard
        let mut q = Dialog::prompt("a", "b", "c", "ยกเลิก", "ตกลง");
        assert!(q.focused_mut().is_some());
        let r = q.layout(&mut p, area).input.unwrap();
        assert_eq!(q.hit_part(&mut p, area, r.x + 2, r.y + 2), Some(DialogHit::Input));
    }

    #[test]
    fn a_small_window_and_many_fields_stay_inside() {
        let mut p = Mono;
        for (w, h, n) in [(300, 400, 2), (1100, 300, 2), (200, 200, 0), (1100, 700, 10), (120, 120, 3)] {
            let area = Rect::new(0, 0, w, h);
            let mut d = find_window(n);
            d.top = 84;
            d.message = "คำอธิบายยาวมาก ".repeat(20);
            let l = d.layout(&mut p, area);
            assert!(l.card.x >= 0 && l.card.right() <= w, "{w}x{h}x{n}: inside across: {:?}", l.card);
            assert!(l.card.y >= 0, "{w}x{h}x{n}");
            assert!(l.card.bottom() <= h || l.card.y == 0, "{w}x{h}x{n}: inside down, or at the top and the window is lower than any box: {:?}", l.card);
            for b in &l.buttons {
                assert!(b.x >= l.card.x && b.right() <= l.card.right(), "buttons in the box");
            }
            // drawing does not panic with long labels
            d.fields.iter_mut().for_each(|f| f.0 = "ป้ายยาวมาก ".repeat(30));
            draw(&mut p, &d, area, &Theme::PHAI, 0.0, &|_| 0.0);
        }
        // many fields in a window that holds them: the tighter pitch keeps the buttons in view
        let area = Rect::new(0, 0, 1100, 720);
        let l = find_window(10).layout(&mut p, area);
        assert!(l.card.bottom() <= 720 && l.buttons[0].bottom() <= 720);
    }

    #[test]
    fn round_choices_take_the_choice_from_their_group_and_many_go_two_to_a_row() {
        let mut p = Mono;
        let mut d = Dialog { ticks: vec![("look=red".into(), "แดง".into(), true), ("look=yellow".into(), "เหลือง".into(), false), ("look=green".into(), "เขียว".into(), false), ("stop".into(), "หยุด".into(), false)], ..Dialog::confirm("a", "b", "ยกเลิก", "ตกลง") };
        assert_eq!(d.toggle(1), Some(true));
        assert_eq!(d.tick_states().iter().filter(|t| t.1).count(), 1, "one of the group");
        assert_eq!(radio(&d.tick_states(), "look"), Some("yellow"));
        assert_eq!(d.toggle(1), Some(true), "chosen again, it stays");
        assert_eq!(d.toggle(3), Some(true), "a tick box beside them turns on its own");
        assert_eq!(radio(&d.tick_states(), "look"), Some("yellow"));
        assert_eq!(d.toggle(3), Some(false));
        assert_eq!((radio_group("look=red"), radio_group("stop")), (Some("look"), None));
        assert_eq!(radio(&d.tick_states(), "other"), None);
        // sixteen choices in a low window: two to a row, all inside
        d.ticks = (0..16).map(|i| (format!("p={i}"), format!("ข้อ {i}"), i == 0)).collect();
        for h in [900, 560, 420] {
            let area = Rect::new(0, 0, 1100, h);
            let l = d.layout(&mut p, area);
            assert!(l.card.bottom() <= h || l.card.y == 0, "{h}: {:?}", l.card);
            assert!(l.ticks.iter().all(|r| r.x >= l.card.x && r.right() <= l.card.right() && r.bottom() <= l.buttons[0].y), "{h}");
            let (x, y) = (l.ticks[15].x + 3, l.ticks[15].y + 3);
            assert_eq!(d.hit_part(&mut p, area, x, y), Some(DialogHit::Tick(15)));
            draw(&mut p, &d, area, &Theme::PHAI, 0.0, &|_| 0.0);
        }
        assert!(d.layout(&mut p, Rect::new(0, 0, 1100, 420)).ticks[8].y == d.layout(&mut p, Rect::new(0, 0, 1100, 420)).ticks[0].y, "the ninth beside the first");
    }

    fn font_window() -> Dialog {
        use crate::dialogparts::Part;
        let faces: Vec<String> = (0..40).map(|i| format!("Face {i:02}")).collect();
        Dialog::with_pages(
            "แบบอักษร",
            vec![
                Page::new("แบบอักษร")
                    .row(vec![Part::list("face", "แบบอักษร", faces, Some(3), 5, true).weight(2), Part::number("size", "ขนาด", 16.0, "", 0.5, 1.0, 1638.0, 1)])
                    .row(vec![Part::choice("under", "ขีดเส้นใต้", &["(ไม่มี)", "เส้นเดียว", "เส้นคู่"], Some(0)), Part::colour("color", "สี", None, "อัตโนมัติ")])
                    .row(vec![Part::tick("strike", "ขีดทับ", false), Part::tick("pos=sup", "ตัวยก", false), Part::tick("pos=sub", "ตัวห้อย", false)])
                    .row(vec![Part::own("preview", "ตัวอย่าง", 60)]),
                Page::new("ขั้นสูง").row(vec![Part::number("scale", "มาตราส่วน", 100.0, "%", 1.0, 1.0, 600.0, 0), Part::button("set", "ตั้ง")]),
            ],
            600,
            "ยกเลิก",
            "ตกลง",
        )
    }

    #[test]
    fn pages_of_parts_are_pressed_and_typed_in() {
        use crate::EditKey as E;
        let mut p = Mono;
        let area = Rect::new(0, 0, 1200, 800);
        let mut d = font_window();
        let l = d.layout(&mut p, area);
        assert_eq!((l.card.w, l.tabs.len(), l.parts.len()), (600, 2, 4), "as wide as asked, two tabs, four rows");
        assert!(l.parts[3][0].body.bottom() <= l.buttons[0].y, "the parts above the buttons");
        assert_eq!(d.part_focus, Some((0, 0)), "the first part has the keyboard");
        let at = |r: Rect| (r.x + 3, r.y + 3);
        // the size's arrows
        let (x, y) = at(l.parts[0][1].up.unwrap());
        assert_eq!(d.press(&mut p, area, x, y), DialogPress::Changed("size".into()));
        assert_eq!(d.number("size"), Some(16.5));
        // a row of the list chosen
        let rows = l.parts[0][0].rows.unwrap();
        let (x, y) = (rows.x + 5, rows.y + 2 + parts::LIST_ROW + 5);
        assert_eq!(d.press(&mut p, area, x, y), DialogPress::Changed("face".into()));
        assert_eq!((d.chosen("face"), d.text_of("face").as_deref()), (Some(1), Some("Face 01")), "the second row shown");
        // typed in the list's line: the list follows
        d.part_focus = Some((0, 0));
        d.key(&mut p, DialogKey::Edit(E::SelectAll));
        for c in "face 2".chars() {
            d.key(&mut p, DialogKey::Edit(E::Char(c)));
        }
        assert_eq!(d.chosen("face"), Some(20));
        assert!(d.wheel(&mut p, area, x, y, 2) && matches!(&d.pages[0].rows[0][0].kind, PartKind::List(lb) if lb.combo.top == 22), "the wheel scrolls the list");
        // the choice opens, a row of it chosen; the list is over everything
        let (x, y) = at(l.parts[1][0].body);
        assert_eq!(d.press(&mut p, area, x, y), DialogPress::Nothing);
        let lr = crate::combo::list_rect(l.parts[1][0].body, match &d.pages[0].rows[1][0].kind { PartKind::Choice(c) => c, _ => unreachable!() }, area);
        assert_eq!(d.press(&mut p, area, lr.x + 10, lr.y + 4 + 2 * crate::combo::ROW + 4), DialogPress::Changed("under".into()));
        assert_eq!(d.text_of("under").as_deref(), Some("เส้นคู่"));
        // the colour's palette: a swatch
        let (x, y) = at(l.parts[1][1].body);
        d.press(&mut p, area, x, y);
        let pl = parts::palette_rect(l.parts[1][1].body, true, area);
        let red = parts::palette_cells(pl, true).into_iter().find(|(_, c)| *c == Some((255, 0, 0))).unwrap().0;
        assert_eq!(d.press(&mut p, area, red.x + 2, red.y + 2), DialogPress::Changed("color".into()));
        assert_eq!(d.colour("color"), Some(Some((255, 0, 0))));
        // open again, Escape closes the palette, not the window
        d.press(&mut p, area, x, y);
        assert_eq!(d.key(&mut p, DialogKey::Escape), DialogPress::Nothing);
        assert!(matches!(&d.pages[0].rows[1][1].kind, PartKind::Colour(c) if !c.open));
        // round choices: one of the group
        let (x, y) = at(l.parts[2][1].body);
        d.press(&mut p, area, x, y);
        let (x, y) = at(l.parts[2][2].body);
        d.press(&mut p, area, x, y);
        assert_eq!((d.choice_of("pos").as_deref(), d.ticked("pos=sup")), (Some("sub"), Some(false)));
        let (x, y) = at(l.parts[2][0].body);
        d.press(&mut p, area, x, y);
        assert_eq!(d.ticked("strike"), Some(true));
        // Tab goes round the parts; space turns a tick
        d.part_focus = Some((2, 0));
        assert_eq!(d.key(&mut p, DialogKey::Edit(E::Char(' '))), DialogPress::Changed("strike".into()));
        assert_eq!(d.ticked("strike"), Some(false));
        d.key(&mut p, DialogKey::Tab);
        assert_eq!(d.part_focus, Some((2, 1)));
        d.key(&mut p, DialogKey::BackTab);
        d.key(&mut p, DialogKey::BackTab);
        assert_eq!(d.part_focus, Some((1, 1)));
        // the second page by its tab: its parts, its button keeps the window open
        let (x, y) = at(l.tabs[1]);
        d.press(&mut p, area, x, y);
        assert_eq!((d.page, d.part_focus), (1, Some((0, 0))));
        let l2 = d.layout(&mut p, area);
        assert_eq!(l2.card, l.card, "the card keeps its size between pages");
        let (x, y) = at(l2.parts[0][1].body);
        assert_eq!(d.press(&mut p, area, x, y), DialogPress::Pressed("set".into()));
        assert_eq!(d.key(&mut p, DialogKey::Edit(E::Down)), DialogPress::Nothing, "the button has the keyboard");
        d.part_focus = Some((0, 0));
        assert_eq!(d.key(&mut p, DialogKey::Edit(E::Down)), DialogPress::Changed("scale".into()));
        assert_eq!(d.text_of("scale").as_deref(), Some("99 %"));
        d.key(&mut p, DialogKey::PageDown);
        assert_eq!(d.page, 0, "round to the first page");
        // Enter answers with the main button; Escape with cancel
        assert_eq!(d.key(&mut p, DialogKey::Edit(E::Enter)), DialogPress::Answer("ok".into()));
        assert_eq!(d.key(&mut p, DialogKey::Escape), DialogPress::Answer("cancel".into()));
        let (x, y) = at(l.buttons[1]);
        assert_eq!(d.press(&mut p, area, x, y), DialogPress::Answer("ok".into()));
        // drawing, the program's box drawn by it
        let mut drawn = Vec::new();
        draw_with(&mut p, &d, area, &Theme::PHAI, 0.0, &|_| 0.0, &mut |_, id, r| drawn.push((id.to_string(), r)));
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].0, "preview");
        // a window too small: nothing panics, the buttons stay inside
        for (w, h) in [(300, 300), (120, 90)] {
            let small = Rect::new(0, 0, w, h);
            let l = d.layout(&mut p, small);
            assert!(l.card.right() <= w && l.buttons.iter().all(|b| b.x >= l.card.x));
            draw(&mut p, &d, small, &Theme::PHAI, 0.0, &|_| 0.0);
            d.press(&mut p, small, 10, 10);
        }
    }

    #[test]
    fn a_plain_dialog_answers_keys_as_before() {
        use crate::EditKey as E;
        let mut p = Mono;
        let mut d = find_window(2);
        assert_eq!(d.key(&mut p, DialogKey::Tab), DialogPress::Nothing);
        assert_eq!(d.focus, 1);
        d.key(&mut p, DialogKey::Edit(E::Char('z')));
        assert_eq!(d.texts()[1], "z", "typed over the field chosen by Tab");
        assert_eq!(d.key(&mut p, DialogKey::Edit(E::Enter)), DialogPress::Answer("go".into()));
        assert_eq!(d.key(&mut p, DialogKey::Escape), DialogPress::Answer("cancel".into()));
        assert_eq!(Dialog::alert("a", "b", "ok").key(&mut p, DialogKey::PageDown), DialogPress::Nothing);
        let area = Rect::new(0, 0, 1100, 720);
        let l = d.layout(&mut p, area);
        assert_eq!(d.press(&mut p, area, l.ticks[0].x + 2, l.ticks[0].y + 2), DialogPress::Changed("case".into()));
        assert!(d.tick_states()[0].1);
    }

    /// A picture beside the title (an app's icon as it is installed): the words stand right of it, the
    /// card is never shorter than it, the picture drawn where it was given; one too large is left out.
    /// An empty list says what to do (its hint, each line); with rows, or without a hint, nothing of it.
    #[test]
    fn an_empty_list_says_its_hint() {
        struct Seen(Mono, Vec<String>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.1.push(s.to_string());
                self.0.width(s, size, b)
            }
            fn width(&mut self, s: &str, size: f32, b: bool) -> f32 {
                self.0.width(s, size, b)
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let area = Rect::new(0, 0, 1100, 720);
        let with = |items: Vec<String>| Dialog { pages: vec![parts::Page::new("p").row(vec![parts::Part::list("b", "บุ๊กมาร์ก", items, None, 6, false).hint("ยังไม่มีบุ๊กมาร์ก\nพิมพ์ชื่อแล้วกด เพิ่ม")])], ..Dialog::default() };
        let mut p = Seen(Mono, Vec::new());
        draw(&mut p, &with(vec![]), area, &Theme::default(), 0.0, &|_| 0.0);
        assert!(p.1.iter().any(|w| w == "ยังไม่มีบุ๊กมาร์ก") && p.1.iter().any(|w| w == "พิมพ์ชื่อแล้วกด เพิ่ม"), "{:?}", p.1);
        let mut p = Seen(Mono, Vec::new());
        draw(&mut p, &with(vec!["บทนำ".into()]), area, &Theme::default(), 0.0, &|_| 0.0);
        assert!(!p.1.iter().any(|w| w.contains("ยังไม่มี")) && p.1.iter().any(|w| w == "บทนำ"));
        assert!(matches!(parts::Part::tick("t", "t", false).hint("x").kind, PartKind::Tick(false)), "only a list takes one");
    }

    #[test]
    fn a_picture_stands_beside_the_title() {
        struct Seen(Mono, Vec<Rect>, Vec<i32>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, x: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.2.push(x);
                self.0.width(s, size, b)
            }
            fn width(&mut self, s: &str, size: f32, b: bool) -> f32 {
                self.0.width(s, size, b)
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn image(&mut self, _: &[u8], _: usize, _: usize, dest: Rect) {
                self.1.push(dest);
            }
        }
        let area = Rect::new(0, 0, 1100, 720);
        let plain = Dialog::confirm("ติดตั้งแอป?", "ร้านไผ่", "ยกเลิก", "ติดตั้ง");
        let mut d = plain.clone();
        d.picture = Some(crate::Picture::new(40, 40, vec![0u8; 40 * 40 * 4]));
        let mut p = Seen(Mono, Vec::new(), Vec::new());
        let (l0, l1) = (plain.layout(&mut p, area), d.layout(&mut p, area));
        assert!(l1.card.h >= l0.card.h && l1.card.h >= PAD + 40, "never shorter than the picture");
        draw(&mut p, &d, area, &Theme::default(), 0.0, &|_| 0.0);
        assert_eq!(p.1, vec![Rect::new(l1.card.x + PAD, l1.card.y + PAD + 2, 40, 40)]);
        assert_eq!(p.2[0], l1.card.x + PAD + 52, "the title right of it");
        // too large: not drawn, the words where they always were
        d.picture = Some(crate::Picture::new(200, 200, vec![0u8; 200 * 200 * 4]));
        let mut p = Seen(Mono, Vec::new(), Vec::new());
        draw(&mut p, &d, area, &Theme::default(), 0.0, &|_| 0.0);
        assert!(p.1.is_empty());
        let x = d.layout(&mut p, area).card.x;
        assert_eq!(p.2[0], x + PAD);
    }

    /// Round choices as cards with pictures (Word's แนวตั้ง / แนวนอน): the row as tall as the picture and
    /// its words, a click anywhere on a card chooses it and unchooses the others, each card's picture
    /// drawn at its size inside it; a picture on another part is not taken.
    /// A part hidden (WinForms' Visible) takes no room, no keys and no clicks; a row of none shown takes no height;
    /// shown again it is where it was designed; the setters fill a window designed in Studio, an id not there
    /// changing nothing.
    #[test]
    fn parts_hidden_take_no_room_and_setters_fill_a_designed_window() {
        use crate::dialogparts::{page_height, page_layout, Part};
        let page = || {
            Page::new("ข้อมูล")
                .row(vec![Part::text("a", "", "1"), Part::text("b", "", "2").hidden(true), Part::text("c", "", "3")])
                .row(vec![Part::text("d", "", "").hidden(true)])
                .row(vec![Part::words("0 แหล่ง").named("count")])
        };
        let (rects, _) = page_layout(&page(), 0, 0, 400);
        assert_eq!(rects[0][1].body.w, 0, "hidden: no room");
        assert!(rects[0][0].body.w > 150 && rects[0][2].body.right() == 400, "the two shown share the row");
        assert_eq!(rects[1].len(), 1, "a hidden row keeps its places");
        let all = Page::new("x").row(vec![Part::text("a", "", "1")]).row(vec![Part::words("0 แหล่ง")]);
        assert_eq!(page_height(&page(), 400), page_height(&all, 400), "a row of none shown takes no height");
        let mut d = Dialog::with_pages("ข้อมูล", vec![page()], 440, "ยกเลิก", "ตกลง");
        assert!(!d.focusable().contains(&(0, 1)) && !d.focusable().contains(&(1, 0)));
        d.set_shown("b", true);
        assert!(d.focusable().contains(&(0, 1)));
        // the focus on a part hidden goes to one shown
        d.part_focus = Some((0, 0));
        d.set_shown("a", false);
        assert_eq!(d.part_focus, Some((0, 1)));
        // the setters
        d.set_text("count", "3 แหล่ง");
        assert_eq!(d.part("count").map(|p| p.label.as_str()), Some("3 แหล่ง"));
        d.set_text("c", "เก้า");
        assert_eq!(d.text_of("c").as_deref(), Some("เก้า"));
        d.set_number("nothing", 1.0);
        d.set_tick("nothing", true);
        let mut r = Dialog::with_pages("ก", vec![Page::new("ก").row(vec![Part::tick("how=feet", "ก", true), Part::tick("how=ends", "ข", false), Part::tick("x", "ค", false).mixed(true)])], 440, "ยกเลิก", "ตกลง");
        r.set_tick("how=ends", true);
        assert_eq!(r.choice_of("how").as_deref(), Some("ends"), "one of a round choice on, the rest off");
        r.set_choice_of("how", "feet");
        assert_eq!((r.ticked("how=feet"), r.ticked("how=ends")), (Some(true), Some(false)));
        r.set_tick("x", true);
        assert!(!r.mixed("x") && r.ticked("x") == Some(true), "a tick of three states set: on, no longer mixed");
    }

    #[test]
    fn round_choices_may_be_cards_with_pictures() {
        use crate::dialogparts::Part;
        struct Seen(Mono, Vec<Rect>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.0.width(s, size, b)
            }
            fn width(&mut self, s: &str, size: f32, b: bool) -> f32 {
                self.0.width(s, size, b)
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn image(&mut self, _: &[u8], _: usize, _: usize, dest: Rect) {
                self.1.push(dest);
            }
        }
        let pic = || crate::Picture::new(48, 60, vec![0u8; 48 * 60 * 4]);
        assert!(Part::number("n", "", 1.0, "", 1.0, 0.0, 9.0, 0).picture(pic()).picture.is_none());
        assert!(Part::tick("t", "", false).picture(crate::Picture::new(0, 0, Vec::new())).picture.is_none());
        let mut d = Dialog::with_pages(
            "ตั้งค่าหน้ากระดาษ",
            vec![Page::new("ระยะขอบ").row(vec![Part::tick("orient=portrait", "แนวตั้ง", true).picture(pic()), Part::tick("orient=landscape", "แนวนอน", false).picture(pic())]).row(vec![Part::tick("mirror", "ขอบกระจก", false)])],
            480,
            "ยกเลิก",
            "ตกลง",
        );
        let area = Rect::new(0, 0, 1100, 720);
        let mut p = Seen(Mono, Vec::new());
        let l = d.layout(&mut p, area);
        let card = l.parts[0][1].body;
        assert_eq!(card.h, 60 + 8 + 26, "the picture, its room and its words");
        assert!(l.parts[1][0].body.y >= card.bottom(), "the next row under the cards");
        // a click under the picture, on the card's words, chooses it
        assert_eq!(d.press(&mut p, area, card.x + card.w / 2, card.bottom() - 6), DialogPress::Changed("orient=landscape".into()));
        assert_eq!(d.choice_of("orient").as_deref(), Some("landscape"));
        assert_eq!(d.ticked("orient=portrait"), Some(false));
        draw(&mut p, &d, area, &Theme::PHAI, 0.0, &|_| 0.0);
        assert_eq!(p.1.len(), 2, "both pictures drawn");
        assert!(p.1.iter().all(|r| r.w == 48 && r.h == 60));
        assert_eq!(p.1[1].x, card.x + (card.w - 48) / 2, "centred in its card");
    }

    /// A list with a tick box and a colour square a row (Outlook's Color Categories): a click on the tick turns
    /// it and chooses the row, a click on the words only chooses it, Space turns the chosen row's tick; a list
    /// without ticks types its Space as before; drawn with the swatches in light and glass.
    #[test]
    fn a_list_s_rows_may_have_ticks_and_colours() {
        use crate::dialogparts::Part;
        use crate::EditKey as E;
        let mut p = Mono;
        let area = Rect::new(0, 0, 1200, 800);
        let names: Vec<String> = ["แดง", "ส้ม", "เหลือง"].iter().map(|s| s.to_string()).collect();
        let page = Page::new("หมวด").row(vec![Part::list("cats", "หมวด", names.clone(), Some(0), 5, false)
            .ticks(vec![true])
            .swatches(vec![(220, 40, 40), (240, 140, 20), (240, 200, 0)])]);
        let mut d = Dialog::with_pages("หมวดทั้งหมด", vec![page], 400, "ปิด", "ปิด");
        let ticks = |d: &Dialog| match &d.pages[0].rows[0][0].kind {
            PartKind::List(lb) => lb.ticks.clone(),
            _ => panic!(),
        };
        assert_eq!(ticks(&d), [true, false, false], "padded to the rows");
        let l = d.layout(&mut p, area);
        let rows = l.parts[0][0].rows.unwrap();
        let row_y = |i: i32| rows.y + 2 + i * parts::LIST_ROW + 5;
        // the second row's tick
        assert_eq!(d.press(&mut p, area, rows.x + 8, row_y(1)), DialogPress::Changed("cats".into()));
        assert_eq!((ticks(&d), d.chosen("cats")), (vec![true, true, false], Some(1)));
        // the third row's words: chosen, its tick as it was
        assert_eq!(d.press(&mut p, area, rows.x + 120, row_y(2)), DialogPress::Changed("cats".into()));
        assert_eq!((ticks(&d), d.chosen("cats")), (vec![true, true, false], Some(2)));
        // Space
        d.part_focus = Some((0, 0));
        assert_eq!(d.key(&mut p, DialogKey::Edit(E::Char(' '))), DialogPress::Changed("cats".into()));
        assert_eq!(ticks(&d), [true, true, true]);
        assert_eq!(d.text_of("cats").as_deref(), Some("เหลือง"), "Space is not typed");
        // drawn: the red square, inside its row, after the tick
        #[derive(Default)]
        struct Seen(Vec<(Rect, u32)>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, f: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push((r, f(r.x, r.y, -5.0)));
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
        let mut seen = Seen::default();
        draw(&mut seen, &d, area, &Theme::LIGHT, 0.0, &|_| 0.0);
        let red = seen.0.iter().find(|(_, c)| *c == crate::rgba(220, 40, 40, 255)).map(|(r, _)| *r).expect("the red square");
        assert!(red.w == 14 && red.x >= rows.x + parts::LIST_TICK && red.y >= rows.y && red.bottom() <= rows.y + parts::LIST_ROW + 2);
        // a list without ticks: Space typed into its line, no tick made
        let mut plain = Dialog::with_pages("x", vec![Page::new("x").row(vec![Part::list("l", "l", names, Some(0), 3, false)])], 400, "ปิด", "ปิด");
        plain.part_focus = Some((0, 0));
        plain.key(&mut p, DialogKey::Edit(E::Char(' ')));
        assert!(matches!(&plain.pages[0].rows[0][0].kind, PartKind::List(lb) if lb.ticks.is_empty()));
        // ticks on a part that is not a list: nothing
        assert!(matches!(Part::tick("t", "t", false).ticks(vec![true]).kind, PartKind::Tick(false)));
        // none given: none
        assert!(matches!(Part::list("l", "l", vec!["ก".into()], None, 3, false).ticks(Vec::new()).kind, PartKind::List(lb) if lb.ticks.is_empty()));
        // a choice takes colour squares too (one of Outlook's 25 colours, จดหมายไผ่); a tick box does not
        assert!(matches!(Part::choice("c", "สี", &["แดง", "พีช"], Some(0)).swatches(vec![(220, 38, 38)]).kind, PartKind::Choice(c) if c.swatches == [(220, 38, 38)]));
        assert!(matches!(Part::tick("t", "t", false).swatches(vec![(1, 2, 3)]).kind, PartKind::Tick(false)));
    }

    #[test]
    fn a_tick_of_three_states_goes_mixed_on_off_mixed() {
        use crate::dialogparts::Part;
        use crate::EditKey as E;
        let mut p = Mono;
        let area = Rect::new(0, 0, 1200, 800);
        let page = Page::new("การจัดแนว").row(vec![Part::tick("wrap", "ตัดข้อความ", true).mixed(true)]).row(vec![Part::tick("shrink", "ย่อให้พอดี", true).mixed(false)]).row(vec![Part::tick("a=1", "หนึ่ง", false).mixed(true)]);
        let mut d = Dialog::with_pages("จัดรูปแบบเซลล์", vec![page], 400, "ยกเลิก", "ตกลง");
        // mixed: neither on nor off, the program told so
        assert!(d.mixed("wrap") && d.ticked("wrap") == Some(false));
        assert!(!d.mixed("shrink") && d.ticked("shrink") == Some(true), "three states, shown on");
        assert_eq!(d.part("a=1").unwrap().mixed, None, "a round choice is never mixed");
        // a click: on, off, mixed again, on (Windows' three-state box)
        let l = d.layout(&mut p, area);
        let r = l.parts[0][0].body;
        let (x, y) = (r.x + 9, r.y + r.h / 2);
        let mut seen = Vec::new();
        for _ in 0..4 {
            d.press(&mut p, area, x, y);
            seen.push((d.mixed("wrap"), d.ticked("wrap").unwrap()));
        }
        assert_eq!(seen, [(false, true), (false, false), (true, false), (false, true)]);
        // Space does the same; a tick of two stays two
        d.part_focus = Some((1, 0));
        d.key(&mut p, DialogKey::Edit(E::Char(' ')));
        d.key(&mut p, DialogKey::Edit(E::Char(' ')));
        assert!(d.mixed("shrink"), "off, then mixed");
        let mut two = Part::tick("t", "t", false);
        let (mut on, mut m) = (false, two.mixed);
        Part::turn_tick(&mut on, &mut m, false);
        Part::turn_tick(&mut on, &mut m, false);
        assert_eq!((on, m), (false, None));
        two = two.mixed(true);
        assert!(matches!(two.kind, PartKind::Tick(false)) && two.mixed == Some(true), "mixed shows unticked");
        // drawn: the accent's bar inside the box
        struct Seen(Vec<(Rect, u32)>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, f: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push((r, f(r.x, r.y, -5.0)));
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
        let d2 = Dialog::with_pages("x", vec![Page::new("x").row(vec![Part::tick("wrap", "ตัดข้อความ", false).mixed(true)])], 400, "ยกเลิก", "ตกลง");
        let mut seen = Seen(Vec::new());
        draw(&mut seen, &d2, area, &Theme::LIGHT, 0.0, &|_| 0.0);
        let t = Theme::LIGHT;
        assert!(seen.0.iter().any(|(r, c)| *c == crate::rgba(t.accent.0, t.accent.1, t.accent.2, 255) && r.w == 10 && r.h == 2), "the mixed bar");
    }
}
