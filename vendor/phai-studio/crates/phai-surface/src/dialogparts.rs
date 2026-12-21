//! The parts of a full settings window ([`crate::Dialog::pages`]), as Word's Font, Paragraph and
//! Page Setup windows have them: pages chosen by tabs across the top, and on each page rows of
//! parts side by side: headings, words, lines to type, number boxes with up/down arrows and a unit
//! (`2.54 ซม.`, `12 พ.`), drop-down choices, a list that stays open (a font list, each name in its
//! own face), colour buttons with a palette of swatches, tick boxes and round choices, buttons that
//! keep the window open (the Tabs window's ตั้ง / ล้าง), and a box the program draws itself (a
//! preview: [`PartKind::Own`]).
//!
//! The dialog does the clicking and typing ([`crate::Dialog::press`], [`crate::Dialog::key`]) and
//! says what changed ([`DialogPress::Changed`]), so the program can draw its preview again; the
//! program reads the values when the window is answered ([`crate::Dialog::text_of`] and the like).
//! Asked by ใบไผ่ (phai-office, 2026-12-08): Word's formatting windows, for every program.

use crate::combo::{self, Combo};
use crate::{edit, fit, fit_face, rgba, Edit, Painter, Rect, Rgb, Theme};

/// A page of a dialog: its tab's words and its rows of parts, top to bottom.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub title: String,
    pub rows: Vec<Vec<Part>>,
}

impl Page {
    pub fn new(title: &str) -> Page {
        Page { title: title.into(), rows: Vec::new() }
    }
    /// A row of parts side by side (their widths shared by [`Part::weight`]).
    pub fn row(mut self, parts: Vec<Part>) -> Page {
        self.rows.push(parts);
        self
    }
}

/// One part of a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// What the program knows it by; a tick whose id is `group=value` is a round choice.
    pub id: String,
    /// Its words: over a box, beside a tick, on a button, a heading's or a line of words.
    pub label: String,
    pub kind: PartKind,
    /// Its share of the row's width (0 counts as 1).
    pub weight: u8,
    /// Greyed: shown, but it cannot be changed (Word's boxes that do not apply).
    pub off: bool,
    /// A tick of three states, for things that differ (Excel's จัดรูปแบบเซลล์ over cells some wrapped, some not):
    /// None a tick of two; `Some(true)` mixed, drawn with a dash, neither on nor off (the program leaves
    /// each thing as it is); `Some(false)` on or off as the tick says. A click goes mixed, on, off, mixed
    /// (Windows' three-state box). Given by [`Part::mixed`].
    pub mixed: Option<bool>,
    /// A round choice drawn as a card: this picture over its words, the chosen ringed in the accent
    /// (Word's แนวตั้ง / แนวนอน, the columns' presets, a chart's kinds). Given by [`Part::picture`].
    pub picture: Option<crate::Picture>,
    /// Not shown (WinForms' Visible = false): it takes no room in its row, is not drawn, takes no keys or clicks;
    /// a row of none shown takes no height. A window designed whole in Studio shows only what the document
    /// has (the notes there are, a chart's rows and series). Given by [`Part::hidden`].
    pub hidden: bool,
    /// Words that are a figure read out (Word's จำนวนคำ: 1,234): in the words' colour, bold, at the right of
    /// its place, beside its quieter label. Given by [`Part::value`] (kind `value` in a form).
    pub value: bool,
}

/// What a part is.
#[derive(Debug, Clone, PartialEq)]
pub enum PartKind {
    /// Words as a heading, with a thin line after them (Word's "ลักษณะพิเศษ" over the ticks).
    Heading,
    /// A line of quieter words.
    Words,
    /// A line to type in.
    Text(Edit),
    /// A number with up/down arrows and its unit.
    Number(Number),
    /// One of a few, in a drop-down list.
    Choice(Combo),
    /// A list that stays open, with a line to type over it (Word's font and size lists).
    List(ListBox),
    /// A colour: a button showing it; a click opens a palette of swatches.
    Colour(Colour),
    /// A tick box (or a round choice, by its id).
    Tick(bool),
    /// A button that keeps the window open; the program hears of it ([`DialogPress::Pressed`]).
    Button,
    /// A box this tall the program draws (a preview), through phai-app's `Program::paint_part`.
    Own(i32),
}

impl Part {
    fn new(id: &str, label: &str, kind: PartKind) -> Part {
        Part { id: id.into(), label: label.into(), kind, weight: 1, off: false, mixed: None, picture: None, hidden: false, value: false }
    }
    pub fn heading(label: &str) -> Part {
        Part::new("", label, PartKind::Heading)
    }
    pub fn words(label: &str) -> Part {
        Part::new("", label, PartKind::Words)
    }
    /// A line of words that is a figure (a count): drawn dark, bold, at the right; named to be set as the window opens.
    pub fn value(mut self) -> Part {
        if self.kind == PartKind::Words {
            self.value = true;
        }
        self
    }
    /// A heading or a line of words given a name, so the program can change its words as the window opens
    /// ([`crate::Dialog::set_text`]: a count, a version); it still takes no keys or clicks.
    pub fn named(mut self, id: &str) -> Part {
        if matches!(self.kind, PartKind::Heading | PartKind::Words) {
            self.id = id.to_string();
        }
        self
    }
    pub fn text(id: &str, label: &str, value: &str) -> Part {
        Part::new(id, label, PartKind::Text(Edit::new(value)))
    }
    /// A number box: `value` shown with `unit` (`ซม.`, `พ.`, `%`, or none), `step` per arrow,
    /// never below `min` nor above `max`, `digits` after the point.
    #[allow(clippy::too_many_arguments)]
    pub fn number(id: &str, label: &str, value: f64, unit: &str, step: f64, min: f64, max: f64, digits: u8) -> Part {
        let mut n = Number { edit: Edit::new(""), step, min, max, unit: unit.into(), digits };
        n.set(value);
        Part::new(id, label, PartKind::Number(n))
    }
    /// A number box left empty (a value that differs across what is chosen, or "automatic").
    pub fn number_blank(id: &str, label: &str, unit: &str, step: f64, min: f64, max: f64, digits: u8) -> Part {
        Part::new(id, label, PartKind::Number(Number { edit: Edit::new(""), step, min, max, unit: unit.into(), digits }))
    }
    pub fn choice(id: &str, label: &str, items: &[&str], chosen: Option<usize>) -> Part {
        let mut c = Combo::new(items.iter().map(|s| s.to_string()).collect());
        c.chosen = chosen.filter(|&i| i < items.len());
        Part::new(id, label, PartKind::Choice(c))
    }
    /// A list of `rows` rows shown; `faces`: each item drawn in the font face it names.
    pub fn list(id: &str, label: &str, items: Vec<String>, chosen: Option<usize>, rows: usize, faces: bool) -> Part {
        let typed = Edit::new(chosen.and_then(|i| items.get(i)).cloned().unwrap_or_default());
        let mut combo = Combo::new(items);
        combo.chosen = chosen.filter(|&i| i < combo.items.len());
        let mut l = ListBox { combo, rows: rows.max(1), faces, typed, ticks: Vec::new(), swatches: Vec::new(), hint: String::new() };
        l.keep_in_view();
        Part::new(id, label, PartKind::List(l))
    }
    /// A colour button; `auto` the words for no colour of its own (`อัตโนมัติ`, `ไม่มีสี`).
    pub fn colour(id: &str, label: &str, value: Option<Rgb>, auto: &str) -> Part {
        Part::new(id, label, PartKind::Colour(Colour { value, auto: auto.into(), open: false, none_is_empty: false }))
    }
    /// A colour box whose no-colour is no fill at all ([`Colour::none_is_empty`]): shading, a page's colour.
    pub fn no_fill(mut self) -> Part {
        if let PartKind::Colour(c) = &mut self.kind {
            c.none_is_empty = true;
        }
        self
    }
    pub fn tick(id: &str, label: &str, on: bool) -> Part {
        Part::new(id, label, PartKind::Tick(on))
    }
    pub fn button(id: &str, label: &str) -> Part {
        Part::new(id, label, PartKind::Button)
    }
    /// A box `h` tall the program draws, with `label` over it when not empty.
    pub fn own(id: &str, label: &str, h: i32) -> Part {
        Part::new(id, label, PartKind::Own(h))
    }
    pub fn weight(mut self, w: u8) -> Part {
        self.weight = w;
        self
    }
    /// A list's words while it has no rows (what to do to have one); any other part keeps none.
    pub fn hint(mut self, words: &str) -> Part {
        if let PartKind::List(l) = &mut self.kind {
            l.hint = words.into();
        }
        self
    }

    /// A list's tick boxes, one a row, as given (a row past them is unticked); none when `on` is empty; nothing
    /// for another part.
    pub fn ticks(mut self, on: Vec<bool>) -> Part {
        if let (PartKind::List(l), false) = (&mut self.kind, on.is_empty()) {
            let mut on = on;
            on.resize(l.combo.items.len(), false);
            l.ticks = on;
        }
        self
    }
    /// A list's or a choice's colour squares, one a row (a row past them has none); nothing for another part.
    pub fn swatches(mut self, colours: Vec<Rgb>) -> Part {
        match &mut self.kind {
            PartKind::List(l) => l.swatches = colours,
            PartKind::Choice(c) => c.swatches = colours,
            _ => {}
        }
        self
    }
    /// A tick or round choice drawn as a card with `pic` over its words ([`Part::picture`]'s field); a
    /// picture of no pixels, or another part, stays as it is.
    pub fn picture(mut self, pic: crate::Picture) -> Part {
        if matches!(self.kind, PartKind::Tick(_)) && pic.w > 0 && pic.h > 0 {
            self.picture = Some(pic);
        }
        self
    }
    /// Not shown ([`Part::hidden`]'s field).
    pub fn hidden(mut self, hidden: bool) -> Part {
        self.hidden = hidden;
        self
    }
    pub fn off(mut self, off: bool) -> Part {
        self.off = off;
        self
    }

    /// A tick box of three states ([`Part::mixed`]'s field), shown mixed when `mixed`; a round choice
    /// or another part stays as it is.
    pub fn mixed(mut self, mixed: bool) -> Part {
        if matches!(self.kind, PartKind::Tick(_)) && crate::dialog::radio_group(&self.id).is_none() {
            self.mixed = Some(mixed);
            if mixed {
                self.kind = PartKind::Tick(false);
            }
        }
        self
    }

    /// The next state of a tick clicked or given Space (`on` its tick, `mixed` its [`Part::mixed`]): a round
    /// choice on; a tick of two the other; a tick of three mixed, on, off, mixed.
    pub(crate) fn turn_tick(on: &mut bool, mixed: &mut Option<bool>, round: bool) {
        match *mixed {
            _ if round => *on = true,
            Some(true) => {
                *mixed = Some(false);
                *on = true;
            }
            Some(false) if !*on => *mixed = Some(true),
            _ => *on = !*on,
        }
    }

    /// Whether Tab stops on it.
    pub(crate) fn takes_keys(&self) -> bool {
        !self.off && !self.hidden && !matches!(self.kind, PartKind::Heading | PartKind::Words | PartKind::Own(_))
    }
    /// Its height on the page.
    fn height(&self) -> i32 {
        let label = if self.label.is_empty() { 0 } else { LABEL };
        match &self.kind {
            PartKind::Heading => 26,
            PartKind::Words => 22,
            PartKind::Text(_) | PartKind::Number(_) | PartKind::Choice(_) | PartKind::Colour(_) => label + BOX,
            PartKind::Tick(_) => self.picture.as_ref().map(|pic| CARD_PAD + pic.h as i32 + CARD_WORDS).unwrap_or(26),
            PartKind::Button => BOX,
            PartKind::List(l) => label + BOX + 4 + l.rows as i32 * LIST_ROW + 4,
            PartKind::Own(h) => label + (*h).max(8),
        }
    }
}

/// A number box's value and rules.
#[derive(Debug, Clone, PartialEq)]
pub struct Number {
    /// What is shown and typed (`2.54 ซม.`).
    pub edit: Edit,
    pub step: f64,
    pub min: f64,
    pub max: f64,
    pub unit: String,
    pub digits: u8,
}

impl Number {
    /// The number typed (its unit, if typed, ignored; Thai digits read), None when it is empty or
    /// not a number.
    pub fn value(&self) -> Option<f64> {
        leading_number(&self.edit.text)
    }
    /// Shows `v` (kept between min and max) with its unit.
    pub fn set(&mut self, v: f64) {
        let v = if v.is_finite() { v.clamp(self.min, self.max) } else { self.min };
        let mut s = format!("{:.*}", self.digits as usize, v);
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        if s == "-0" {
            s = "0".into();
        }
        let shown = if self.unit.is_empty() { s } else { format!("{s} {}", self.unit) };
        self.edit = Edit::new(shown);
    }
    /// One step up (`dir` 1) or down (-1), from the value typed (from min when none), on to the
    /// next multiple of the step as Word's arrows go.
    pub fn step_by(&mut self, dir: i32) {
        let now = self.value().unwrap_or(if dir > 0 { self.min - self.step } else { self.min });
        let st = if self.step > 0.0 { self.step } else { 1.0 };
        let k = now / st;
        let to = if dir > 0 { (k + 1e-9).floor() + 1.0 } else { (k - 1e-9).ceil() - 1.0 };
        self.set(to * st);
    }
}

/// The number at the start of `s`: digits (Thai or Arabic), a point, a sign; the rest (a unit) left.
pub fn leading_number(s: &str) -> Option<f64> {
    let mut t = String::new();
    for c in s.trim().chars() {
        let c = match c {
            '๐'..='๙' => char::from(b'0' + (c as u32 - '๐' as u32) as u8),
            ',' => '.',
            c => c,
        };
        if c.is_ascii_digit() || (c == '.' && !t.contains('.')) || ((c == '-' || c == '+') && t.is_empty()) {
            t.push(c);
        } else if c == ' ' && t.is_empty() {
            continue;
        } else {
            break;
        }
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A length's unit, as a window's number boxes show them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Cm,
    Mm,
    Inch,
    Point,
    Pica,
}

impl Unit {
    /// Its words in a box.
    pub fn words(self) -> &'static str {
        match self {
            Unit::Cm => "ซม.",
            Unit::Mm => "มม.",
            Unit::Inch => "นิ้ว",
            Unit::Point => "พ.",
            Unit::Pica => "pi",
        }
    }
    /// Points in one of it.
    pub fn points(self) -> f64 {
        match self {
            Unit::Cm => 72.0 / 2.54,
            Unit::Mm => 72.0 / 25.4,
            Unit::Inch => 72.0,
            Unit::Point => 1.0,
            Unit::Pica => 12.0,
        }
    }
}

/// A length typed in a box, in points: the number in the unit typed after it (`2 นิ้ว`, `1.5"`,
/// `12 pt`, `3 ซม.`, `10 มม.`), else in `unit`. None when there is no number.
pub fn length_points(s: &str, unit: Unit) -> Option<f64> {
    let v = leading_number(s)?;
    let rest: String = s.trim().trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+' | ' ') || ('๐'..='๙').contains(&c)).trim().to_lowercase();
    let u = match rest.as_str() {
        "" => unit,
        r if r.starts_with("ซม") || r.starts_with("cm") || r.starts_with("เซนติเมตร") => Unit::Cm,
        r if r.starts_with("มม") || r.starts_with("mm") || r.starts_with("มิลลิเมตร") => Unit::Mm,
        r if r.starts_with("นิ้ว") || r.starts_with("in") || r.starts_with('"') || r.starts_with('”') => Unit::Inch,
        r if r.starts_with("พ") || r.starts_with("pt") || r.starts_with("จุด") => Unit::Point,
        r if r.starts_with("pi") => Unit::Pica,
        _ => unit,
    };
    Some(v * u.points())
}

/// A list that stays open, with its line to type.
#[derive(Debug, Clone, PartialEq)]
pub struct ListBox {
    /// Its items, the one chosen and the first shown (`top`).
    pub combo: Combo,
    /// Rows shown at once.
    pub rows: usize,
    /// Each item drawn in the face it names (a font list).
    pub faces: bool,
    /// The line over it: the item chosen, or what is being typed.
    pub typed: Edit,
    /// A tick box at the start of each row (Outlook's Color Categories); empty: none. Clicked, or Space on the
    /// row chosen, it turns and the row is chosen ([`Part::ticks`]).
    pub ticks: Vec<bool>,
    /// A colour square before each row's words (a category's colour); empty: none ([`Part::swatches`]).
    pub swatches: Vec<Rgb>,
    /// Its words while it has no rows, quiet in its middle (ยังไม่มีบุ๊กมาร์ก); empty: none ([`Part::hint`]).
    pub hint: String,
}

/// How far a row's words start when the list has ticks: past the box.
pub const LIST_TICK: i32 = 24;

impl ListBox {
    /// Turns row `i`'s tick and chooses the row; false when there are no ticks or no such row.
    pub fn toggle(&mut self, i: usize) -> bool {
        let Some(on) = self.ticks.get_mut(i) else { return false };
        *on = !*on;
        self.choose(i);
        true
    }
    fn keep_in_view(&mut self) {
        let n = self.rows.max(1);
        if let Some(i) = self.combo.chosen {
            if i < self.combo.top {
                self.combo.top = i;
            } else if i >= self.combo.top + n {
                self.combo.top = i + 1 - n;
            }
        }
        self.combo.top = self.combo.top.min(self.combo.items.len().saturating_sub(n));
    }
    /// Chooses item `i`, its words in the line.
    pub fn choose(&mut self, i: usize) {
        if i < self.combo.items.len() {
            self.combo.chosen = Some(i);
            self.typed = Edit::new(self.combo.items[i].clone());
            self.keep_in_view();
        }
    }
    /// Chooses item `i` and shows it in the middle of the rows (a window opening with the font in use: Word's).
    pub fn choose_centred(&mut self, i: usize) {
        if i < self.combo.items.len() {
            self.choose(i);
            let n = self.rows.max(1);
            self.combo.top = i.saturating_sub(n / 2).min(self.combo.items.len().saturating_sub(n));
        }
    }
    /// What was typed found in the list: the item equal to it (any case), else the first that
    /// starts with it; chosen and shown. Nothing is chosen when none does (a size typed that is
    /// not in the list stays as typed).
    pub fn follow_typed(&mut self) {
        let t = self.typed.text.trim().to_lowercase();
        if t.is_empty() {
            return;
        }
        let items = &self.combo.items;
        let hit = items.iter().position(|s| s.to_lowercase() == t).or_else(|| items.iter().position(|s| s.to_lowercase().starts_with(&t)));
        self.combo.chosen = hit;
        if hit.is_some() {
            self.keep_in_view();
        }
    }
    /// Scrolls `by` rows, never past either end.
    pub fn scroll(&mut self, by: i32) {
        let last = self.combo.items.len().saturating_sub(self.rows.max(1)) as i32;
        self.combo.top = (self.combo.top as i32 + by).clamp(0, last.max(0)) as usize;
    }
}

/// A colour button's value; `open` while its palette shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Colour {
    /// None: no colour of its own (automatic).
    pub value: Option<Rgb>,
    /// The words of the palette's first row (`อัตโนมัติ`); empty: no such row.
    pub auto: String,
    pub open: bool,
    /// None means no colour at all (a fill, `ไม่มีสี`): drawn white with a red stroke across, as Word draws
    /// No Color, never black (which reads as a black fill); else None is automatic, drawn black as text is.
    pub none_is_empty: bool,
}

/// What a press or a key did in a dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogPress {
    /// Nothing the program needs to hear (a box focused, a page shown, a list scrolled).
    Nothing,
    /// A button that closes the window: its id (phai-app answers the dialog with it).
    Answer(String),
    /// A part's value changed: its id (the program may draw its preview again).
    Changed(String),
    /// A button part that keeps the window open: its id.
    Pressed(String),
}

/// A key in a dialog, as phai-app gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKey {
    Edit(crate::EditKey),
    Tab,
    BackTab,
    Escape,
    PageUp,
    PageDown,
}

/// The words over a box.
pub const LABEL: i32 = 18;
/// A box's height.
pub const BOX: i32 = 30;
/// A row's height in an open list.
pub const LIST_ROW: i32 = 24;
/// The gap between parts in a row and between rows.
pub const GAP: i32 = 12;
/// The row of tabs.
pub const TABS: i32 = 34;
/// A number box's arrows' width.
const ARROWS: i32 = 18;
/// The room between a number box's arrows and its right edge.
const ARROWS_IN: i32 = 4;

/// Where one part is: its label, its body (box, tick row, list...), and for a number box its two
/// arrows, for a list its rows' box.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PartRects {
    pub label: Rect,
    pub body: Rect,
    pub up: Option<Rect>,
    pub down: Option<Rect>,
    pub rows: Option<Rect>,
}

/// The rows of `page` laid out from (x, y), `w` wide: each part's rects, in rows; and the height used.
pub fn page_layout(page: &Page, x: i32, y: i32, w: i32) -> (Vec<Vec<PartRects>>, i32) {
    let mut out = Vec::with_capacity(page.rows.len());
    let mut cy = y;
    for row in &page.rows {
        if row.is_empty() {
            out.push(Vec::new());
            cy += GAP;
            continue;
        }
        let shown = row.iter().filter(|p| !p.hidden).count();
        if shown == 0 {
            // a row of parts none shown: no room, rects of nothing (indexes stay those of the row)
            out.push(row.iter().map(|_| PartRects { label: Rect::new(x, cy, 0, 0), body: Rect::new(x, cy, 0, 0), ..PartRects::default() }).collect());
            continue;
        }
        let total: i32 = row.iter().filter(|p| !p.hidden).map(|p| p.weight.max(1) as i32).sum();
        let room = (w - GAP * (shown as i32 - 1)).max(shown as i32 * 8);
        let last = row.iter().rposition(|p| !p.hidden).unwrap_or(0);
        let mut cx = x;
        let mut rects = Vec::with_capacity(row.len());
        let h = row.iter().filter(|p| !p.hidden).map(Part::height).max().unwrap_or(0);
        for (i, p) in row.iter().enumerate() {
            if p.hidden {
                rects.push(PartRects { label: Rect::new(cx, cy, 0, 0), body: Rect::new(cx, cy, 0, 0), ..PartRects::default() });
                continue;
            }
            let pw = if i == last { (x + w - cx).max(8) } else { room * p.weight.max(1) as i32 / total };
            let label_h = if p.label.is_empty() || matches!(p.kind, PartKind::Tick(_) | PartKind::Button | PartKind::Heading | PartKind::Words) { 0 } else { LABEL };
            let label = Rect::new(cx, cy, pw, label_h);
            let by = cy + label_h;
            let mut r = PartRects { label, ..PartRects::default() };
            match &p.kind {
                PartKind::Number(_) => {
                    // one box, its two small arrows inside at its right end (the look survey of phai-office,
                    // 2026-12-12: not two framed buttons beside it, as old Windows'); a click on them is theirs
                    r.body = Rect::new(cx, by, pw.max(8), BOX);
                    let ax = cx + pw.max(8) - ARROWS - ARROWS_IN;
                    r.up = Some(Rect::new(ax, by + 3, ARROWS, BOX / 2 - 3));
                    r.down = Some(Rect::new(ax, by + BOX / 2, ARROWS, BOX - BOX / 2 - 3));
                }
                PartKind::List(l) => {
                    r.body = Rect::new(cx, by, pw, BOX);
                    r.rows = Some(Rect::new(cx, by + BOX + 4, pw, l.rows as i32 * LIST_ROW + 4));
                }
                PartKind::Own(hh) => r.body = Rect::new(cx, by, pw, (*hh).max(8)),
                PartKind::Heading | PartKind::Words => r.body = Rect::new(cx, cy, pw, p.height()),
                PartKind::Tick(_) => r.body = Rect::new(cx, cy, pw, p.height()),
                _ => r.body = Rect::new(cx, by, pw, BOX),
            }
            rects.push(r);
            cx += pw + GAP;
        }
        out.push(rects);
        cy += h + GAP;
    }
    (out, (cy - y - GAP).max(0))
}

/// The page's height (rows and gaps).
pub fn page_height(page: &Page, w: i32) -> i32 {
    page_layout(page, 0, 0, w).1
}

/// Word's palette: the Office theme's ten colours (background 1, text 1, background 2, text 2,
/// accents 1-6) as a first row, then five rows of their tints and shades; then the ten standard
/// colours.
pub const THEME_COLOURS: [Rgb; 10] =
    [(255, 255, 255), (0, 0, 0), (231, 230, 230), (68, 84, 106), (68, 114, 196), (237, 125, 49), (165, 165, 165), (255, 192, 0), (91, 155, 213), (112, 173, 71)];
pub const STANDARD_COLOURS: [Rgb; 10] =
    [(192, 0, 0), (255, 0, 0), (255, 192, 0), (255, 255, 0), (146, 208, 80), (0, 176, 80), (0, 176, 240), (0, 112, 192), (0, 32, 96), (112, 48, 160)];

/// The tint (k > 0, toward white) or shade (k < 0, toward black) of `c`, `k` of the way.
fn tint(c: Rgb, k: f32) -> Rgb {
    let f = |v: u8| -> u8 {
        let v = v as f32;
        (if k >= 0.0 { v + (255.0 - v) * k } else { v * (1.0 + k) }).round().clamp(0.0, 255.0) as u8
    };
    (f(c.0), f(c.1), f(c.2))
}

/// The palette's colours: row 0 the theme's, rows 1-5 their tints and shades as Word lays them
/// (white darker 5-50 %, black lighter 50-5 %, light colours darker, the rest lighter 80/60/40 %
/// and darker 25/50 %), row 6 the standard colours.
pub fn palette() -> Vec<Vec<Rgb>> {
    let mut rows = vec![THEME_COLOURS.to_vec()];
    for k in 0..5 {
        rows.push(
            THEME_COLOURS
                .iter()
                .map(|&c| {
                    let lum = (c.0 as u32 * 3 + c.1 as u32 * 6 + c.2 as u32) / 10;
                    let ks: [f32; 5] = if c == (255, 255, 255) {
                        [-0.05, -0.15, -0.25, -0.35, -0.5]
                    } else if c == (0, 0, 0) {
                        [0.5, 0.35, 0.25, 0.15, 0.05]
                    } else if lum > 200 {
                        [-0.1, -0.25, -0.5, -0.75, -0.9]
                    } else {
                        [0.8, 0.6, 0.4, -0.25, -0.5]
                    };
                    tint(c, ks[k])
                })
                .collect(),
        );
    }
    rows.push(STANDARD_COLOURS.to_vec());
    rows
}

const SWATCH: i32 = 18;
const SWATCH_GAP: i32 = 4;

/// Where an open palette goes for a colour button at `b` inside `area`: under it (over it when
/// there is no room below), never past the right edge.
pub fn palette_rect(b: Rect, has_auto: bool, area: Rect) -> Rect {
    let w = 10 * (SWATCH + SWATCH_GAP) - SWATCH_GAP + 16;
    let h = 8 + if has_auto { 30 } else { 0 } + 18 + 6 * (SWATCH + SWATCH_GAP) + 4 + 18 + SWATCH + 8;
    let x = b.x.min(area.right() - w).max(area.x);
    let below = Rect::new(x, b.bottom() + 4, w, h);
    if below.bottom() > area.bottom() && b.y - 4 - h >= area.y {
        Rect::new(x, b.y - 4 - h, w, h)
    } else {
        below
    }
}

/// The swatches of an open palette at `l`: (rect, colour); the first, when `has_auto`, the
/// automatic row (colour None).
pub fn palette_cells(l: Rect, has_auto: bool) -> Vec<(Rect, Option<Rgb>)> {
    let mut out = Vec::with_capacity(72);
    let mut y = l.y + 8;
    if has_auto {
        out.push((Rect::new(l.x + 8, y, l.w - 16, 26), None));
        y += 30;
    }
    let rows = palette();
    y += 18;
    for (ri, row) in rows.iter().enumerate() {
        if ri == 6 {
            y += 4 + 18;
        }
        for (ci, &c) in row.iter().enumerate() {
            out.push((Rect::new(l.x + 8 + ci as i32 * (SWATCH + SWATCH_GAP), y, SWATCH, SWATCH), Some(c)));
        }
        y += SWATCH + SWATCH_GAP;
    }
    out
}

/// A colour as `RRGGBB`.
pub fn hex(c: Rgb) -> String {
    format!("{:02X}{:02X}{:02X}", c.0, c.1, c.2)
}

/// `RRGGBB` (a `#` before it allowed) as a colour.
pub fn from_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some((v(0)?, v(2)?, v(4)?))
}

/// Draws a tick box (or a round choice) in `r` with its words.
pub fn draw_tick(p: &mut dyn Painter, r: Rect, words: &str, on: bool, round: bool, off: bool, t: &Theme) {
    let b = Rect::new(r.x, r.y + (r.h - 18) / 2, 18, 18);
    let (fill, edge) = if on { (rgba(t.accent.0, t.accent.1, t.accent.2, 255), rgba(t.accent.0, t.accent.1, t.accent.2, 255)) } else { (rgba(t.field.0, t.field.1, t.field.2, t.field_a.max(60)), rgba(t.rim.0, t.rim.1, t.rim.2, 140)) };
    if round {
        p.round(b, 9.0, &mut |_, _, dd| if dd > -1.4 { edge } else { rgba(t.field.0, t.field.1, t.field.2, t.field_a.max(60)) });
        if on {
            p.round(Rect::new(b.x + 5, b.y + 5, 8, 8), 4.0, &mut |_, _, _| fill);
        }
    } else {
        p.round(b, 4.0, &mut |_, _, dd| if dd > -1.4 { edge } else { fill });
        if on {
            // the tick: two short strokes made of small squares
            for k in 0..4 {
                p.fill(Rect::new(b.x + 3 + k, b.y + 8 + k, 2, 2), rgba(255, 255, 255, 255));
            }
            for k in 0..7 {
                p.fill(Rect::new(b.x + 6 + k, b.y + 11 - k, 2, 2), rgba(255, 255, 255, 255));
            }
        }
    }
    let ink = if off { t.dim } else { t.text };
    let words = fit(p, words, 13.0, false, (r.w - 28) as f32);
    p.text(&words, 13.0, r.x + 28, r.y + (r.h as f32 / 2.0 + 13.0 * 0.42).round() as i32, ink, false);
}

/// The room over a card's picture and under it for its words ([`Part::picture`]).
const CARD_PAD: i32 = 8;
const CARD_WORDS: i32 = 26;

/// A round choice as a card in `r`: a faint rim, `pic` at its own size centred at its top (cut at the
/// card's sides when the card is narrower), `words` fitted under it; the chosen filled faintly, ringed
/// in the accent, its words bold; greyed when `off`.
pub fn draw_picture_tick(p: &mut dyn Painter, r: Rect, words: &str, pic: &crate::Picture, on: bool, off: bool, t: &Theme) {
    let a = t.accent;
    let (rim, fill) = if on { (rgba(a.0, a.1, a.2, 255), rgba(a.0, a.1, a.2, 40)) } else { (rgba(t.rim.0, t.rim.1, t.rim.2, 90), rgba(0, 0, 0, 0)) };
    let edge = if on { -2.2 } else { -1.2 };
    p.round(r, 6.0, &mut |_, _, d| if d > edge { rim } else { fill });
    let (pw, ph) = (pic.w as i32, pic.h as i32);
    let dest = Rect::new(r.x + (r.w - pw) / 2, r.y + CARD_PAD / 2, pw, ph);
    p.clip(Some(r.grow(-2)));
    p.image(&pic.rgba, pic.w, pic.h, dest);
    if off {
        p.fill(dest, rgba(t.field.0, t.field.1, t.field.2, 140));
    }
    p.clip(None);
    let ink = if off { t.dim } else { t.text };
    let words = fit(p, words, 12.5, false, (r.w - 8) as f32);
    let tw = p.width(&words, 12.5, on) as i32;
    p.text(&words, 12.5, r.x + (r.w - tw) / 2, r.y + CARD_PAD / 2 + ph + 18, ink, on);
}

/// A tick box's mark for mixed (over the empty box [`draw_tick`] drew in `r`): a short bar in the accent.
pub fn draw_mixed(p: &mut dyn Painter, r: Rect, t: &Theme) {
    let b = Rect::new(r.x, r.y + (r.h - 18) / 2, 18, 18);
    p.round(Rect::new(b.x + 4, b.y + 8, 10, 2), 1.0, &mut |_, _, _| rgba(t.accent.0, t.accent.1, t.accent.2, 255));
}

/// A thin accent ring round a part with the keyboard.
fn focus_ring(p: &mut dyn Painter, r: Rect, t: &Theme) {
    let a = rgba(t.accent.0, t.accent.1, t.accent.2, 200);
    let g = r.grow(2);
    p.round(g, 8.0, &mut |_, _, d| if d > -1.5 { a } else { 0 });
}

fn baseline(r: Rect, size: f32) -> i32 {
    r.y + (r.h as f32 / 2.0 + size * 0.42).round() as i32
}

/// Draws a page's parts at their rects; `focus` the part with the keyboard; `own(painter, id,
/// rect)` draws the program's boxes. Open lists and palettes are drawn after, by [`draw_open`].
#[allow(clippy::too_many_arguments)]
pub fn draw_page(p: &mut dyn Painter, page: &Page, rects: &[Vec<PartRects>], focus: Option<(usize, usize)>, phase: f32, t: &Theme, own: &mut dyn FnMut(&mut dyn Painter, &str, Rect)) {
    for (ri, (row, rr)) in page.rows.iter().zip(rects).enumerate() {
        for (ci, (part, r)) in row.iter().zip(rr).enumerate() {
            if part.hidden {
                continue;
            }
            let focused = focus == Some((ri, ci));
            let ink = if part.off { t.dim } else { t.text };
            if r.label.h > 0 {
                let words = fit(p, &part.label, 13.0, false, r.label.w as f32);
                p.text(&words, 13.0, r.label.x, r.label.y + 13, ink, false);
            }
            match &part.kind {
                PartKind::Heading => {
                    let words = fit(p, &part.label, 13.5, true, r.body.w as f32);
                    let w = p.text(&words, 13.5, r.body.x, baseline(r.body, 13.5), t.text, true) as i32;
                    let lx = r.body.x + w + 10;
                    if lx < r.body.right() {
                        p.fill(Rect::new(lx, r.body.y + r.body.h / 2, r.body.right() - lx, 1), rgba(t.rim.0, t.rim.1, t.rim.2, 90));
                    }
                }
                PartKind::Words if part.value => {
                    let words = fit(p, &part.label, 13.0, true, r.body.w as f32);
                    let w = p.width(&words, 13.0, true) as i32;
                    p.text(&words, 13.0, r.body.right() - w, baseline(r.body, 13.0), t.text, true);
                }
                PartKind::Words => {
                    let words = fit(p, &part.label, 13.0, false, r.body.w as f32);
                    p.text(&words, 13.0, r.body.x, baseline(r.body, 13.0), t.dim, false);
                }
                PartKind::Text(e) => {
                    edit::draw_in(p, e, r.body, 10, true, focused && !part.off, phase, "", t);
                }
                PartKind::Number(n) => {
                    edit::draw_in(p, &n.edit, r.body, 10, true, focused && !part.off, phase, "", t);
                    for (k, a) in [r.up, r.down].into_iter().enumerate() {
                        let Some(a) = a else { continue };
                        // a small chevron in the box, no frame of its own
                        let (cx, cy) = (a.x + a.w / 2, a.y + a.h / 2);
                        for i in 0..3 {
                            let w = 7 - 2 * i;
                            let y = if k == 0 { cy + 1 - i } else { cy - 1 + i };
                            p.fill(Rect::new(cx - w / 2, y, w, 1), rgba(ink.0, ink.1, ink.2, 220));
                        }
                    }
                }
                PartKind::Choice(c) => {
                    combo::draw(p, r.body, c, focused, "", 0.0, t);
                }
                PartKind::Colour(c) => {
                    // the theme's box for choosing, as a choice's and a text box's ([`Theme::field_box`])
                    t.field_box(p, r.body, 8.0, focused || c.open, 0.0);
                    let ink = if t.glass || part.off { ink } else { t.readable(ink, t.field, 4.5) };
                    let sw = Rect::new(r.body.x + 12, r.body.y + 7, 34, r.body.h - 14);
                    match c.value {
                        Some(v) => p.round(sw, 3.0, &mut |_, _, d| if d > -1.2 { rgba(t.rim.0, t.rim.1, t.rim.2, 160) } else { rgba(v.0, v.1, v.2, 255) }),
                        None if c.none_is_empty => {
                            // white, a red stroke from corner to corner
                            let (w, h) = (sw.w as f32, sw.h as f32);
                            let len = (w * w + h * h).sqrt().max(1.0);
                            p.round(sw, 3.0, &mut |x, y, d| {
                                let across = (((x - sw.x) as f32 + 0.5) * h + ((y - sw.y) as f32 + 0.5) * w - w * h).abs() / len;
                                if d > -1.2 {
                                    rgba(t.rim.0, t.rim.1, t.rim.2, 160)
                                } else if across < 1.0 {
                                    rgba(220, 40, 40, 255)
                                } else {
                                    rgba(255, 255, 255, 255)
                                }
                            })
                        }
                        None => p.round(sw, 3.0, &mut |_, _, d| if d > -1.2 { rgba(t.rim.0, t.rim.1, t.rim.2, 160) } else { rgba(0, 0, 0, 255) }),
                    }
                    let words = match c.value {
                        Some(v) => format!("#{}", hex(v)),
                        None => c.auto.clone(),
                    };
                    let words = fit(p, &words, 13.0, false, (r.body.w - 80).max(0) as f32);
                    p.text(&words, 13.0, sw.right() + 8, baseline(r.body, 13.0), ink, false);
                    let (cx, cy) = (r.body.right() - 18, r.body.y + r.body.h / 2);
                    for i in 0..4 {
                        let w = 9 - 2 * i;
                        p.fill(Rect::new(cx - w / 2, cy - 2 + i, w, 1), rgba(ink.0, ink.1, ink.2, 220));
                    }
                }
                PartKind::List(l) => {
                    edit::draw_in(p, &l.typed, r.body, 10, true, focused && !part.off, phase, "", t);
                    if let Some(box_) = r.rows {
                        draw_list_rows(p, box_, l, t);
                    }
                }
                PartKind::Tick(on) if part.picture.is_some() => {
                    if let Some(pic) = &part.picture {
                        draw_picture_tick(p, r.body, &part.label, pic, *on, part.off, t);
                    }
                    if focused {
                        focus_ring(p, r.body, t);
                    }
                }
                PartKind::Tick(on) => {
                    draw_tick(p, r.body, &part.label, *on, crate::dialog::radio_group(&part.id).is_some(), part.off, t);
                    if part.mixed == Some(true) {
                        draw_mixed(p, r.body, t);
                    }
                    if focused {
                        focus_ring(p, Rect::new(r.body.x, r.body.y + (r.body.h - 18) / 2, 18, 18), t);
                    }
                }
                PartKind::Button => {
                    p.round(r.body, r.body.h as f32 / 2.0, &mut |_, _, d| if d > -1.2 { rgba(t.rim.0, t.rim.1, t.rim.2, 90) } else { t.lit(if focused { 60 } else { 22 }) });
                    let words = fit(p, &part.label, 13.0, false, (r.body.w - 16) as f32);
                    let w = p.width(&words, 13.0, false) as i32;
                    p.text(&words, 13.0, r.body.x + (r.body.w - w) / 2, baseline(r.body, 13.0), ink, false);
                }
                PartKind::Own(_) => {
                    // white paper with a thin rim; the program draws on it
                    p.round(r.body, 6.0, &mut |_, _, d| if d > -1.2 { rgba(t.rim.0, t.rim.1, t.rim.2, 120) } else { rgba(255, 255, 255, 255) });
                    p.clip(Some(r.body.grow(-1)));
                    own(p, &part.id, r.body.grow(-1));
                    p.clip(None);
                }
            }
            // a colour box in a light or dark theme is ringed by its own field already
            if focused && (matches!(part.kind, PartKind::Button) || (t.glass && matches!(part.kind, PartKind::Colour(_)))) {
                focus_ring(p, r.body, t);
            }
        }
    }
}

/// A list's rows in `b`: each item (in its own face when the list is of faces), the chosen in the
/// accent, a thin bar when there are more than show.
fn draw_list_rows(p: &mut dyn Painter, b: Rect, l: &ListBox, t: &Theme) {
    p.round(b, 6.0, &mut |_, _, d| if d > -1.2 { rgba(t.rim.0, t.rim.1, t.rim.2, 110) } else { rgba(t.field.0, t.field.1, t.field.2, t.field_a.max(60)) });
    let n = l.rows.max(1);
    let all = l.combo.items.len();
    let bar = all > n;
    let w = if bar { b.w - 12 } else { b.w - 4 };
    p.clip(Some(b.grow(-1)));
    if all == 0 && !l.hint.is_empty() {
        // nothing in it yet: what to do, quiet in its middle, each line its own
        let size = 13.0;
        let lines: Vec<&str> = l.hint.lines().collect();
        let top = b.y + (b.h - lines.len() as i32 * 20) / 2;
        for (i, line) in lines.iter().enumerate() {
            let s = crate::fit(p, line, size, false, (b.w - 16) as f32);
            let lw = p.width(&s, size, false) as i32;
            p.text(&s, size, b.x + (b.w - lw) / 2, top + i as i32 * 20 + 14, t.dim, false);
        }
    }
    for (i, item) in l.combo.items.iter().enumerate().skip(l.combo.top).take(n) {
        let row = Rect::new(b.x + 2, b.y + 2 + (i - l.combo.top) as i32 * LIST_ROW, w, LIST_ROW);
        if l.combo.chosen == Some(i) {
            let a = t.accent;
            p.round(row, 4.0, &mut |_, _, _| rgba(a.0, a.1, a.2, 90));
        }
        let size = 13.5;
        let mut x = row.x + 8;
        if let Some(on) = l.ticks.get(i) {
            draw_tick(p, Rect::new(row.x + 4, row.y, 18, row.h), "", *on, false, false, t);
            x = row.x + LIST_TICK;
        }
        if let Some(&c) = l.swatches.get(i) {
            let sq = Rect::new(x, row.y + (row.h - 14) / 2, 14, 14);
            p.round(sq, 3.0, &mut |_, _, d| if d > -1.2 { rgba(c.0 / 2, c.1 / 2, c.2 / 2, 200) } else { rgba(c.0, c.1, c.2, 255) });
            x += 22;
        }
        let room = (row.right() - x - 8) as f32;
        if l.faces {
            let s = fit_face(p, item, item, size, false, room);
            p.text_face(item, &s, size, x, baseline(row, size), t.text, false);
        } else {
            let s = fit(p, item, size, false, room);
            p.text(&s, size, x, baseline(row, size), t.text, false);
        }
    }
    p.clip(None);
    if bar {
        let track = Rect::new(b.right() - 7, b.y + 4, 3, b.h - 8);
        let th = ((track.h as f32 * n as f32 / all as f32) as i32).max(14).min(track.h);
        let ty = track.y + ((track.h - th) as f32 * l.combo.top as f32 / (all - n).max(1) as f32) as i32;
        p.round(Rect::new(track.x, ty, track.w, th), 1.5, &mut |_, _, _| t.lit(90));
    }
}

/// The open list of a choice or the palette of a colour, over everything, `area` the window.
pub fn draw_open(p: &mut dyn Painter, page: &Page, rects: &[Vec<PartRects>], area: Rect, t: &Theme) {
    for (row, rr) in page.rows.iter().zip(rects) {
        for (part, r) in row.iter().zip(rr) {
            match &part.kind {
                PartKind::Choice(c) if c.open => combo::draw_open(p, combo::list_rect(r.body, c, area), c, t),
                PartKind::Colour(c) if c.open => draw_palette(p, palette_rect(r.body, !c.auto.is_empty(), area), c, t),
                _ => {}
            }
        }
    }
}

fn draw_palette(p: &mut dyn Painter, l: Rect, c: &Colour, t: &Theme) {
    let m = t.menu;
    p.round(l, 10.0, &mut |_, _, d| if d > -1.2 { rgba(t.rim.0, t.rim.1, t.rim.2, 110) } else { rgba(m.0, m.1, m.2, 255) });
    let has_auto = !c.auto.is_empty();
    let cells = palette_cells(l, has_auto);
    let mut y = l.y + 8;
    if has_auto {
        let (r, _) = cells[0];
        if c.value.is_none() {
            p.round(r, 4.0, &mut |_, _, _| t.lit(60));
        }
        p.round(Rect::new(r.x + 6, r.y + 5, 16, 16), 2.0, &mut |_, _, d| if d > -1.2 { rgba(t.rim.0, t.rim.1, t.rim.2, 160) } else { rgba(0, 0, 0, 255) });
        p.text(&c.auto, 13.0, r.x + 30, baseline(r, 13.0), t.text, false);
        y += 30;
    }
    p.text("สีของธีม", 12.0, l.x + 8, y + 13, t.dim, false);
    let start = usize::from(has_auto);
    for (i, (r, col)) in cells.iter().enumerate().skip(start) {
        let Some(v) = col else { continue };
        if i - start == 60 {
            p.text("สีมาตรฐาน", 12.0, l.x + 8, r.y - 5, t.dim, false);
        }
        let chosen = c.value == Some(*v);
        p.fill(*r, rgba(v.0, v.1, v.2, 255));
        let edge = if chosen { rgba(t.accent.0, t.accent.1, t.accent.2, 255) } else { rgba(t.rim.0, t.rim.1, t.rim.2, 70) };
        p.fill(Rect::new(r.x, r.y, r.w, 1), edge);
        p.fill(Rect::new(r.x, r.bottom() - 1, r.w, 1), edge);
        p.fill(Rect::new(r.x, r.y, 1, r.h), edge);
        p.fill(Rect::new(r.right() - 1, r.y, 1, r.h), edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_step_and_show_their_unit_and_lengths_read_any_unit() {
        let mut n = match Part::number("left", "ซ้าย", 1.27, "ซม.", 0.1, -10.0, 55.0, 2).kind {
            PartKind::Number(n) => n,
            _ => unreachable!(),
        };
        assert_eq!(n.edit.text, "1.27 ซม.");
        n.step_by(1);
        assert_eq!(n.edit.text, "1.3 ซม.", "up to the next step, as Word's arrows");
        n.step_by(-1);
        n.step_by(-1);
        assert_eq!(n.edit.text, "1.1 ซม.");
        n.set(99.0);
        assert_eq!(n.value(), Some(55.0), "kept under the most");
        n.edit = Edit::new("๒.๕ ซม.");
        assert_eq!(n.value(), Some(2.5), "Thai digits");
        n.edit = Edit::new("");
        n.step_by(1);
        assert_eq!(n.value(), Some(-10.0), "empty: up from the least");
        n.set(-0.0001);
        assert_eq!(n.edit.text, "0 ซม.", "never -0");
        assert_eq!(leading_number("abc"), None);
        assert_eq!(leading_number(" 12.5 pt"), Some(12.5));
        assert_eq!(leading_number("1,5"), Some(1.5), "a comma for the point");
        let close = |a: Option<f64>, b: f64| (a.unwrap() - b).abs() < 1e-6;
        assert!(close(length_points("1 นิ้ว", Unit::Cm), 72.0));
        assert!(close(length_points("2.54", Unit::Cm), 72.0));
        assert!(close(length_points("1\"", Unit::Cm), 72.0));
        assert!(close(length_points("12 pt", Unit::Cm), 12.0));
        assert!(close(length_points("25.4 มม.", Unit::Point), 72.0));
        assert!(close(length_points("1 pi", Unit::Cm), 12.0));
        assert_eq!(length_points("ซม.", Unit::Cm), None);
    }

    #[test]
    fn rows_share_their_width_and_the_tallest_part_sets_the_row() {
        let page = Page::new("แบบอักษร")
            .row(vec![Part::list("latin", "แบบอักษร", vec!["Arial".into(), "Tahoma".into()], Some(1), 6, true).weight(2), Part::number("size", "ขนาด", 16.0, "", 0.5, 1.0, 1638.0, 1)])
            .row(vec![Part::heading("ลักษณะพิเศษ")])
            .row(vec![Part::tick("strike", "ขีดทับ", false), Part::tick("caps", "ตัวพิมพ์ใหญ่ทั้งหมด", true), Part::tick("hidden", "ซ่อน", false)])
            .row(vec![Part::own("preview", "ตัวอย่าง", 70)]);
        let (r, h) = page_layout(&page, 10, 20, 600);
        assert_eq!(r.len(), 4);
        assert!(r[0][0].body.w > r[0][1].body.w, "twice the share");
        // the number's arrows inside its one box, at its right end
        let (body, up, down) = (r[0][1].body, r[0][1].up.unwrap(), r[0][1].down.unwrap());
        assert_eq!(body.right(), 610, "the box to the right edge");
        assert_eq!(up.right(), 610 - ARROWS_IN, "the arrows inside it");
        assert!(up.y >= body.y && down.bottom() <= body.bottom() && up.bottom() <= down.y, "one over the other, in the box");
        assert_eq!(r[0][0].rows.unwrap().h, 6 * LIST_ROW + 4);
        assert!(r[1][0].body.y >= r[0][0].rows.unwrap().bottom(), "the next row under the list");
        assert_eq!(r[2].iter().map(|x| x.body.y).collect::<Vec<_>>(), vec![r[2][0].body.y; 3], "ticks side by side");
        assert_eq!(r[3][0].body.h, 70);
        assert_eq!(h, r[3][0].body.bottom() - 20);
        // a narrow window: nothing negative, nothing out of the row
        let (r, _) = page_layout(&page, 0, 0, 30);
        assert!(r.iter().flatten().all(|x| x.body.w >= 8));
    }

    #[test]
    fn a_list_follows_what_is_typed_and_keeps_the_chosen_in_view() {
        let items: Vec<String> = (0..300).map(|i| format!("Font {i:03}")).collect();
        let mut l = match Part::list("f", "", items, Some(250), 8, true).kind {
            PartKind::List(l) => l,
            _ => unreachable!(),
        };
        assert!(l.combo.top <= 250 && 250 < l.combo.top + 8, "the chosen in view");
        l.typed = Edit::new("font 01");
        l.follow_typed();
        assert_eq!(l.combo.chosen, Some(10), "the first that starts with it, any case");
        assert_eq!(l.combo.top, 10);
        l.typed = Edit::new("Font 299");
        l.follow_typed();
        assert_eq!((l.combo.chosen, l.combo.top), (Some(299), 292), "never past the end");
        l.typed = Edit::new("zzz");
        l.follow_typed();
        assert_eq!(l.combo.chosen, None, "typed and not in the list: none chosen");
        l.scroll(-1000);
        assert_eq!(l.combo.top, 0);
        l.choose(5);
        assert_eq!(l.typed.text, "Font 005");
        l.choose(5000);
        assert_eq!(l.combo.chosen, Some(5), "past the end: nothing");
    }

    #[test]
    fn the_palette_has_seventy_colours_and_finds_them() {
        let rows = palette();
        assert_eq!((rows.len(), rows.iter().map(Vec::len).sum::<usize>()), (7, 70));
        assert_eq!(rows[1][0], (242, 242, 242), "white 5 % darker");
        assert_eq!(rows[5][1], (13, 13, 13), "black 5 % lighter");
        assert_eq!(rows[1][4], tint((68, 114, 196), 0.8), "an accent 80 % lighter");
        assert_eq!(rows[6][1], (255, 0, 0));
        let area = Rect::new(0, 0, 800, 600);
        let l = palette_rect(Rect::new(700, 100, 120, 30), true, area);
        assert!(l.right() <= 800 && l.y > 130, "inside the window, below");
        let cells = palette_cells(l, true);
        assert_eq!(cells.len(), 71);
        assert_eq!(cells[0].1, None, "the automatic row first");
        assert!(cells.iter().all(|(r, _)| r.right() <= l.right() && r.bottom() <= l.bottom()), "every swatch inside");
        let low = palette_rect(Rect::new(10, 560, 120, 30), false, area);
        assert!(low.bottom() <= 560, "no room below: above");
        assert_eq!((hex((255, 0, 16)), from_hex("#FF0010"), from_hex("12345")), ("FF0010".to_string(), Some((255, 0, 16)), None));
        assert_eq!(from_hex("ฟฟ00"), None);
    }

    /// A canvas of real pixels on a ground: solid (a Windows window: glass is shaded over what is
    /// there) or frosted (phai-app's pictures and Phai Desktop: glass shows the desktop's dark grove
    /// through it, whatever the dialog under it is). Words are kept, not drawn, with their colours.
    struct Ground {
        px: crate::Pixels,
        frosted: bool,
        glassed: Vec<Rect>,
        words: Vec<(String, i32, i32, Rgb)>,
    }

    impl Painter for Ground {
        fn fill(&mut self, r: Rect, c: u32) {
            self.px.fill(r, c);
        }
        fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
            self.px.round(r, radius, paint);
        }
        fn glass(&mut self, r: Rect, radius: f32, dark: f32, glow: f32) {
            self.glassed.push(r);
            if self.frosted {
                self.px.round(r, radius, &mut |_, _, _| rgba(12, 52, 34, 255));
            }
            self.px.glass(r, radius, dark, glow);
        }
        fn text(&mut self, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool) -> f32 {
            self.words.push((s.to_string(), x, baseline, color));
            self.width(s, size, bold)
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
    }

    impl Ground {
        fn rgb(&self, x: i32, y: i32) -> Rgb {
            let c = self.px.at(x, y);
            (((c >> 16) & 255) as u8, ((c >> 8) & 255) as u8, (c & 255) as u8)
        }
        /// The middle of a box (words are not drawn: it is the box's own colour).
        fn middle(&self, r: Rect) -> Rgb {
            self.rgb(r.x + r.w / 2, r.y + r.h / 2)
        }
        fn ink(&self, words: &str) -> Rgb {
            self.words.iter().find(|w| w.0 == words).unwrap_or_else(|| panic!("{words} drawn")).3
        }
    }

    fn near(a: Rgb, b: Rgb) -> bool {
        (a.0 as i32 - b.0 as i32).abs() <= 2 && (a.1 as i32 - b.1 as i32).abs() <= 2 && (a.2 as i32 - b.2 as i32).abs() <= 2
    }

    /// ใบไผ่'s watermark window (phai-office, 2026-12-09): its choice boxes were dark green glass with
    /// dark words in the light theme, unreadable. A choice box and a colour box are the theme's
    /// field, as the text box beside them, in the light and dark themes, on a solid and on a frosted
    /// ground; glass only in Phai's glass theme; their words and their open list's always stand out.
    #[test]
    fn a_choice_box_is_read_in_every_theme_on_every_ground() {
        for t in Theme::ALL {
            for frosted in [false, true] {
                let how = format!("{} on a {} ground", t.name, if frosted { "frosted" } else { "solid" });
                let page = Page::new("")
                    .row(vec![Part::text("text", "ข้อความ", "URGENT")])
                    .row(vec![Part::choice("lang", "ภาษา", &["ไทย", "อังกฤษ"], Some(0)), Part::colour("colour", "สี", Some((192, 192, 192)), "อัตโนมัติ")])
                    .row(vec![Part::choice("size", "ขนาด", &["อัตโนมัติ", "36", "72"], None)]);
                let mut d = crate::Dialog::with_pages("ลายน้ำที่พิมพ์", vec![page], 520, "ยกเลิก", "ตกลง");
                let area = Rect::new(0, 0, 900, 700);
                let mut g = Ground { px: crate::Pixels::new(900, 700, 1.0), frosted, glassed: Vec::new(), words: Vec::new() };
                g.px.fill(area, Theme::solid(t.window));
                crate::dialog::draw(&mut g, &d, area, &t, 0.0, &|_| 0.0);
                let l = d.layout(&mut g, area);
                let (text, choice, colour, hinted) = (l.parts[0][0].body, l.parts[1][0].body, l.parts[1][1].body, l.parts[2][0].body);
                let (field, words) = (g.middle(choice), g.ink("ไทย"));
                assert!(crate::theme::contrast(words, field) >= 4.5, "{how}: the choice's words {words:?} stand out from its box {field:?}");
                assert!(crate::theme::contrast(g.ink("#C0C0C0"), g.middle(colour)) >= 4.5, "{how}: the colour box's words");
                assert!(!t.glass || g.glassed.contains(&hinted), "{how}: a choice with none chosen too");
                if !t.glass {
                    assert!(near(g.middle(hinted), t.field), "{how}: a choice with none chosen is the same box");
                }
                if t.glass {
                    assert!(g.glassed.contains(&choice) && g.glassed.contains(&colour), "{how}: Phai's own glass");
                } else {
                    assert!(g.glassed.is_empty(), "{how}: no glass anywhere in the window");
                    assert!(near(field, t.field) && near(g.middle(text), t.field) && near(g.middle(colour), t.field), "{how}: the choice {field:?}, the colour box and the text box are the theme's field {:?}", t.field);
                }
                if t.name == "light" {
                    assert!(crate::theme::luminance(field) > 0.8, "{how}: a light box {field:?}");
                }
                // its list open: the menu's paper, the items readable on it
                if let Some(PartKind::Choice(c)) = d.part_mut("size").map(|p| &mut p.kind) {
                    c.open();
                }
                let mut g = Ground { px: crate::Pixels::new(900, 700, 1.0), frosted, glassed: Vec::new(), words: Vec::new() };
                g.px.fill(area, Theme::solid(t.window));
                crate::dialog::draw(&mut g, &d, area, &t, 0.0, &|_| 0.0);
                let (row, ink) = g.words.iter().find(|w| w.0 == "72").map(|w| (Rect::new(w.1 - 4, w.2 - 14, 4, 4), w.3)).expect("the open list's items drawn");
                let paper = g.rgb(row.x, row.y);
                assert!(crate::theme::contrast(ink, paper) >= 4.5, "{how}: an open list's words {ink:?} on {paper:?}");
                if !t.glass {
                    assert!(near(paper, t.menu), "{how}: the open list is the menu's paper {paper:?}");
                }
            }
        }
    }

    /// เอกสารไผ่'s เส้นขอบและการแรเงา (the look survey, 2026-12-12): its fill "ไม่มีสี" was a black swatch, read
    /// as a black fill. A no-fill box with no colour is white with a red stroke across; automatic stays black.
    #[test]
    fn no_colour_is_white_with_a_red_stroke_and_automatic_stays_black() {
        let t = Theme::ALL.into_iter().find(|t| t.name == "light").unwrap();
        let page = Page::new("").row(vec![Part::colour("fill", "สีเติม", None, "ไม่มีสี").no_fill(), Part::colour("ink", "สี", None, "อัตโนมัติ")]);
        let d = crate::Dialog::with_pages("แรเงา", vec![page], 520, "ยกเลิก", "ตกลง");
        let area = Rect::new(0, 0, 900, 700);
        let mut g = Ground { px: crate::Pixels::new(900, 700, 1.0), frosted: false, glassed: Vec::new(), words: Vec::new() };
        g.px.fill(area, Theme::solid(t.window));
        crate::dialog::draw(&mut g, &d, area, &t, 0.0, &|_| 0.0);
        let l = d.layout(&mut g, area);
        let swatch = |b: Rect| Rect::new(b.x + 12, b.y + 7, 34, b.h - 14);
        let (fill, ink) = (swatch(l.parts[0][0].body), swatch(l.parts[0][1].body));
        assert_eq!(g.rgb(fill.x + 5, fill.y + 3), (255, 255, 255), "white");
        let (cx, cy) = (fill.x + fill.w / 2, fill.y + fill.h / 2);
        let red = (-2..=2).any(|dy| g.rgb(cx, cy + dy) == (220, 40, 40));
        assert!(red, "the stroke across its middle");
        assert_eq!(g.middle(ink), (0, 0, 0), "automatic: black, as text is");
    }
}
