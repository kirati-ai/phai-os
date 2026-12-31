//! Typing in a Phai form: an `edit` (one line) or a `textarea` (many lines, wrapped between
//! words). What is typed is the program's ([`Edit`] in [`crate::Live::edits`]); the caret steps over
//! whole letters (a Thai consonant with its vowel and tone marks is one stop) and lines break
//! between words; the Painter says where both are (phai-font on Phai OS: caret stops and its Thai
//! word list), with plain defaults here.

use crate::{Painter, Rect};

/// The words of a text box and where its caret is (a byte offset at a caret stop).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    pub text: String,
    pub caret: usize,
    /// The first line shown (a text area scrolls by lines).
    pub top: usize,
    /// Where a choice of words starts when some are chosen (they run from here to the caret).
    pub anchor: Option<usize>,
    /// Words the program marks (byte ranges of the text): a search's words found in a mail being
    /// read (สารไผ่, 2026-12-09), lit softly behind them in the theme's accent. Gone when the words
    /// change; a range off the text or off a letter's edge is not drawn.
    pub marks: Vec<(usize, usize)>,
    /// A text area's view moved by the wheel or a page ([`scroll`]): drawn from `top` (kept on the
    /// words), not brought back to the caret, until a key or a click moves the caret.
    pub scrolled: bool,
    /// Words an IME is composing (byte range of the text, from [`composed`]): drawn underlined,
    /// not yet the box's own. None in the program's own `Edit`.
    pub composing: Option<(usize, usize)>,
    /// A text area whose long lines do not wrap (WordWrap off: a log, a build's output): its lines are its new
    /// lines only, nothing measured but the lines in view, so a box of 100,000 lines draws as quickly as one of
    /// ten; a line wider than the box is cut at its edge.
    pub nowrap: bool,
    /// How far a text area that does not wrap was scrolled sideways by the person (its bar clicked, the wheel
    /// sideways), in pixels; None: the view follows the caret ([`sideways`]). A key moving the caret, or words
    /// added by the program, give the view back to the caret.
    pub left: Option<i32>,
}

impl Edit {
    pub fn new(text: impl Into<String>) -> Edit {
        let text = text.into();
        let caret = text.len();
        Edit { text, caret, top: 0, anchor: None, marks: Vec::new(), scrolled: false, composing: None, nowrap: false, left: None }
    }

    /// Chooses all the words (the caret at their end): what is typed next replaces them.
    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    /// The words chosen, as a byte range, when any are.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?.min(self.text.len());
        let c = self.caret.min(self.text.len());
        (a != c).then(|| (a.min(c), a.max(c)))
    }
}

/// A key for a text box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    Char(char),
    Enter,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    /// Ctrl+A: all the words chosen.
    SelectAll,
    /// A move with Ctrl, as Windows' boxes take it (Ctrl+← →: a word; Ctrl+Home End: the first and
    /// the last letter); the plain moves are the keys above.
    Go(Move),
    /// A move with Shift held: the words from where the choice began to where the caret goes are
    /// chosen (Shift+← → ↑ ↓ Home End, and with Ctrl too: Ctrl+Shift+← a word).
    Select(Move),
    /// Ctrl+Backspace: the word before the caret taken (Thai words too: where a line may break).
    WordBackspace,
    /// Ctrl+Delete: the word after the caret taken.
    WordDelete,
}

/// Where a caret goes (the owner, 2026-12-15: "อยากได้ shortcut หรือกดปุ่มต่างๆ เหมือน windows เลย").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    /// The start of the line.
    Home,
    /// The end of the line.
    End,
    /// The start of the word (the one before when at a start already).
    WordLeft,
    /// The start of the next word.
    WordRight,
    /// The first letter of all.
    Top,
    /// After the last letter.
    Bottom,
}

/// Where a caret may stand without a painter of its own: not before a Thai vowel or tone mark
/// above or below (U+0E31, U+0E34-0E3A, U+0E47-0E4E).
pub fn plain_stops(text: &str) -> Vec<usize> {
    let mut v = vec![0];
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        if !text[end..].chars().next().is_some_and(|n| matches!(n as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)) {
            v.push(end);
        }
    }
    v.dedup();
    v
}

/// Where a line may break without a painter of its own: after spaces.
pub fn plain_breaks(text: &str) -> Vec<usize> {
    text.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i + 1).collect()
}

/// The lines of `text` in `width` pixels: (start, end) byte ranges, the new line not included.
/// Lines break at new lines, then between words (the painter's breaks), and inside a word only
/// when the word alone is wider than the box (at a caret stop).
pub fn wrap(p: &mut dyn Painter, text: &str, size: f32, width: f32) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for para in text.split('\n') {
        let base = start;
        let end_para = base + para.len();
        let breaks: Vec<usize> = p.breaks(para).into_iter().map(|b| base + b).filter(|b| *b > base && *b < end_para).collect();
        let mut line = base;
        while p.width(&text[line..end_para], size, false) > width {
            // the furthest break that fits, else the furthest caret stop that does (widths only grow
            // with the end, so each is found by halving: a few measures, not one for every stop)
            let furthest = |p: &mut dyn Painter, ends: &[usize]| {
                let k = ends.partition_point(|&e| p.width(&text[line..e], size, false) <= width);
                k.checked_sub(1).map(|k| ends[k])
            };
            let after: Vec<usize> = breaks.iter().copied().filter(|b| *b > line).collect();
            let mut cut = furthest(p, &after);
            if cut.is_none() {
                let stops: Vec<usize> = p.stops(&text[line..end_para]).into_iter().map(|s| line + s).filter(|s| *s > line).collect();
                cut = furthest(p, &stops).or(stops.first().copied());
            }
            let Some(c) = cut else { break };
            out.push((line, c));
            line = c;
        }
        out.push((line, end_para));
        start = end_para + 1;
    }
    out
}

/// The lines of text area `e` in `width` pixels: [`wrap`]ped, or its new lines alone when it does not wrap
/// ([`Edit::nowrap`]) - found without measuring a letter.
pub fn lines_of(p: &mut dyn Painter, e: &Edit, size: f32, width: f32) -> Vec<(usize, usize)> {
    if !e.nowrap {
        return wrap(p, &e.text, size, width);
    }
    let mut out = Vec::new();
    let mut start = 0;
    for (i, _) in e.text.match_indices('\n') {
        out.push((start, i));
        start = i + 1;
    }
    out.push((start, e.text.len()));
    out
}

/// The end of what of line `(s, e)` fits in `width` pixels (a letter's end): halving among its caret stops, a few
/// measures however long the line is.
pub fn fit_end(p: &mut dyn Painter, text: &str, (s, e): (usize, usize), size: f32, width: f32) -> usize {
    if p.width(&text[s..e], size, false) <= width {
        return e;
    }
    let stops: Vec<usize> = p.stops(&text[s..e]).into_iter().map(|k| s + k).filter(|k| *k > s).collect();
    let k = stops.partition_point(|&end| p.width(&text[s..end], size, false) <= width);
    k.checked_sub(1).map(|k| stops[k]).unwrap_or(s)
}

/// The line the caret is on.
pub fn caret_line(lines: &[(usize, usize)], caret: usize) -> usize {
    lines.iter().position(|&(s, e)| caret >= s && caret <= e).unwrap_or(lines.len().saturating_sub(1))
}

/// The caret stop in line `(s, e)` nearest to `x` pixels from the line's start.
/// Widths only grow with the end, so it is found by halving: a few measures however long the line is.
pub fn stop_at(p: &mut dyn Painter, text: &str, (s, e): (usize, usize), size: f32, x: f32) -> usize {
    let stops = p.stops(&text[s..e]);
    if stops.is_empty() {
        return s;
    }
    let k = stops.partition_point(|&st| p.width(&text[s..s + st], size, false) < x);
    let mut best = (s, f32::MAX);
    for st in [k.checked_sub(1), Some(k)].into_iter().flatten().filter_map(|k| stops.get(k).copied()) {
        let d = (p.width(&text[s..s + st], size, false) - x).abs();
        if d < best.1 {
            best = (s + st, d);
        }
    }
    best.0
}

/// How far a text area that does not wrap ([`Edit::nowrap`]) is scrolled sideways, in pixels: none while the
/// caret is in view, else enough that it stands at the box's right edge (a long line typed into runs on past
/// it, as Windows' box scrolls). A text area that wraps never is.
pub fn sideways(p: &mut dyn Painter, e: &Edit, lines: &[(usize, usize)], size: f32, width: f32) -> f32 {
    if !e.nowrap || lines.is_empty() {
        return 0.0;
    }
    // scrolled by the person: where they left it
    if let Some(left) = e.left {
        return left.max(0) as f32;
    }
    let (s, _) = lines[caret_line(lines, e.caret)];
    let x = p.width(&e.text[s..e.caret.clamp(s, e.text.len())], size, false);
    (x - (width - 2.0)).max(0.0)
}

/// The widest of the lines a text area shows from line `top` (inside `inner`, `line_h` apart), in pixels: what
/// its sideways bar measures - the lines in view only, so a log of 100,000 lines measures a page of them.
fn widest(p: &mut dyn Painter, e: &Edit, lines: &[(usize, usize)], top: usize, inner: Rect, line_h: i32, size: f32) -> f32 {
    let rows = (inner.h / line_h.max(1)).max(1) as usize;
    lines.iter().skip(top).take(rows).map(|&(s, en)| p.width(&e.text[s..en], size, false)).fold(0.0, f32::max)
}

/// The height of a text area's sideways bar, in its padding under the last line.
pub const BAR_H: i32 = 5;

/// The sideways bar of a text area that does not wrap ([`Edit::nowrap`]) at `r`: its track and its thumb, when a
/// line in view is wider than the box or the view is scrolled sideways; none else (a box that wraps has none).
/// The thumb is as long as the box is of the widest line in view, where the view is along it.
#[allow(clippy::too_many_arguments)]
fn bar_of(p: &mut dyn Painter, e: &Edit, lines: &[(usize, usize)], top: usize, r: Rect, size: f32, inner: Rect, line_h: i32, shift: f32) -> Option<(Rect, Rect)> {
    if !e.nowrap || lines.is_empty() || inner.w < 8 {
        return None;
    }
    let room = (inner.w - 2).max(1) as f32;
    let wide = widest(p, e, lines, top, inner, line_h, size);
    if wide <= room && shift <= 0.0 {
        return None;
    }
    let all = wide.max(shift + room);
    let track = Rect::new(inner.x, r.y + r.h - BAR_H - 2, inner.w, BAR_H);
    let tw = ((track.w as f32 * room / all).round() as i32).clamp(24.min(track.w), track.w);
    let tx = track.x + ((track.w - tw) as f32 * (shift / (all - room).max(1.0)).clamp(0.0, 1.0)).round() as i32;
    Some((track, Rect::new(tx, track.y, tw, BAR_H)))
}

/// [`bar_of`] for text area `e` at `r`, its words `font_size` points (0: the form's): its track and thumb.
pub fn sideways_bar(p: &mut dyn Painter, e: &Edit, r: Rect, font_size: i32) -> Option<(Rect, Rect)> {
    let (size, inner, line_h) = metrics(r, font_size);
    let lines = lines_of(p, e, size, inner.w as f32);
    let top = view_top(p, e, size, inner, line_h);
    let shift = sideways(p, e, &lines, size, inner.w as f32);
    bar_of(p, e, &lines, top, r, size, inner, line_h, shift)
}

/// A text area that does not wrap scrolled `dx` pixels sideways (right when positive: the wheel sideways), never
/// past its start nor past the end of the widest line in view; the caret stays. True when the view moved.
pub fn scroll_sideways(p: &mut dyn Painter, e: &mut Edit, r: Rect, font_size: i32, dx: f32) -> bool {
    if !e.nowrap {
        return false;
    }
    let (size, inner, line_h) = metrics(r, font_size);
    let lines = lines_of(p, e, size, inner.w as f32);
    let top = view_top(p, e, size, inner, line_h);
    let now = sideways(p, e, &lines, size, inner.w as f32);
    let most = (widest(p, e, &lines, top, inner, line_h, size) - (inner.w - 2) as f32).max(0.0).max(now);
    let to = (now + dx).clamp(0.0, most).round();
    e.left = Some(to as i32);
    (to - now).abs() > 0.5
}

/// Where line `(s, e)` starts to be drawn when the view is `shift` pixels sideways: the first letter at or past
/// it, and how far right of the box's inside that letter stands (less than a letter).
fn shifted(p: &mut dyn Painter, text: &str, (s, e): (usize, usize), size: f32, shift: f32) -> (usize, f32) {
    if shift <= 0.0 {
        return (s, 0.0);
    }
    let stops: Vec<usize> = p.stops(&text[s..e]).into_iter().map(|k| s + k).collect();
    let k = stops.partition_point(|&end| p.width(&text[s..end], size, false) < shift);
    match stops.get(k) {
        Some(&from) => (from, p.width(&text[s..from], size, false) - shift),
        None => (e, 0.0),
    }
}

/// Applies a key to `e` (one line when `single`), the box `width` pixels wide at `size`. True when
/// the words changed.
pub fn key(p: &mut dyn Painter, e: &mut Edit, k: EditKey, single: bool, size: f32, width: f32) -> bool {
    let changed = key_only(p, e, k, single, size, width);
    // a key moves the caret: the view goes back to it
    e.scrolled = false;
    e.left = None;
    if single {
        e.top = line_from(p, &e.text, e.caret, e.top, size, width as f32);
    }
    changed
}

/// The first byte a single line shows, from `top` on, so that the caret is in view in a box
/// `width` pixels wide: a long line scrolls sideways, letter by letter (never inside one).
pub fn line_from(p: &mut dyn Painter, text: &str, caret: usize, top: usize, size: f32, width: f32) -> usize {
    let caret = caret.min(text.len());
    let stops = p.stops(text);
    let mut from = stops.iter().rev().find(|&&s| s <= top.min(caret)).copied().unwrap_or(0);
    let start = from;
    for &s in stops.iter().filter(|&&s| s > start && s <= caret) {
        if p.width(&text[from..caret], size, false) <= width - 2.0 {
            break;
        }
        from = s;
    }
    from
}

/// The end of what fits of a single line from `from` in `width` pixels: a letter's end.
fn line_to(p: &mut dyn Painter, text: &str, from: usize, size: f32, width: f32) -> usize {
    let mut to = from;
    for s in p.stops(&text[from..]) {
        if p.width(&text[from..from + s], size, false) > width {
            break;
        }
        to = from + s;
    }
    to
}

fn key_only(p: &mut dyn Painter, e: &mut Edit, k: EditKey, single: bool, size: f32, width: f32) -> bool {
    if k == EditKey::SelectAll {
        e.select_all();
        return false;
    }
    // Shift with a move: the choice grows or shrinks from where it began
    if let EditKey::Select(m) = k {
        let to = target(p, e, m, single, size, width);
        let from = e.anchor.unwrap_or(e.caret);
        e.caret = to;
        e.anchor = (from != to).then_some(from);
        return false;
    }
    // words chosen: typing replaces them, Backspace and Delete take them, an arrow goes to their end
    if let Some((a, b)) = e.selection() {
        e.anchor = None;
        match k {
            EditKey::Char(c) if single && c == '\n' => return false,
            EditKey::Char(_) | EditKey::Backspace | EditKey::Delete | EditKey::WordBackspace | EditKey::WordDelete => {
                e.marks.clear();
                e.text.replace_range(a..b, "");
                e.caret = a;
                if !matches!(k, EditKey::Char(_)) {
                    return true;
                }
            }
            EditKey::Enter if !single => {
                e.marks.clear();
                e.text.replace_range(a..b, "");
                e.caret = a;
            }
            EditKey::Left => {
                e.caret = a;
                return false;
            }
            EditKey::Right => {
                e.caret = b;
                return false;
            }
            _ => {}
        }
    }
    e.anchor = None;
    let stops = p.stops(&e.text);
    let prev = stops.iter().rev().find(|s| **s < e.caret).copied().unwrap_or(0);
    let next = stops.iter().find(|s| **s > e.caret).copied().unwrap_or(e.text.len());
    match k {
        EditKey::Char(c) => {
            if single && c == '\n' {
                return false;
            }
            e.marks.clear();
            e.text.insert(e.caret, c);
            e.caret += c.len_utf8();
            // a mark typed joins the letter before it: the caret stays after the whole letter
            true
        }
        EditKey::Enter if !single => {
            e.marks.clear();
            e.text.insert(e.caret, '\n');
            e.caret += 1;
            true
        }
        EditKey::Enter => false,
        EditKey::Backspace if e.caret > 0 => {
            // one character back (a tone mark typed by mistake goes alone, as Thai typists expect)
            let c = e.text[..e.caret].chars().next_back().map(char::len_utf8).unwrap_or(1);
            e.marks.clear();
            e.text.replace_range(e.caret - c..e.caret, "");
            e.caret -= c;
            true
        }
        EditKey::Delete if e.caret < e.text.len() => {
            e.marks.clear();
            e.text.replace_range(e.caret..next, "");
            true
        }
        EditKey::Left => {
            e.caret = prev;
            false
        }
        EditKey::Right => {
            e.caret = next;
            false
        }
        EditKey::Home | EditKey::End | EditKey::Up | EditKey::Down => {
            let m = match k {
                EditKey::Home => Move::Home,
                EditKey::End => Move::End,
                EditKey::Up => Move::Up,
                _ => Move::Down,
            };
            e.caret = target(p, e, m, single, size, width);
            false
        }
        EditKey::Go(m) => {
            e.caret = target(p, e, m, single, size, width);
            false
        }
        EditKey::WordBackspace if e.caret > 0 => {
            let from = target(p, e, Move::WordLeft, single, size, width);
            e.marks.clear();
            e.text.replace_range(from..e.caret, "");
            e.caret = from;
            true
        }
        EditKey::WordDelete if e.caret < e.text.len() => {
            let to = target(p, e, Move::WordRight, single, size, width);
            e.marks.clear();
            e.text.replace_range(e.caret..to, "");
            true
        }
        _ => false,
    }
}

/// Where the caret of `e` goes by `m`: a letter by the painter's stops (never between a letter and
/// its marks), a word by where a line may break (Thai words too, which have no spaces between
/// them), a line by the lines as the box wraps them.
fn target(p: &mut dyn Painter, e: &Edit, m: Move, single: bool, size: f32, width: f32) -> usize {
    let caret = e.caret.min(e.text.len());
    match m {
        Move::Left => p.stops(&e.text).iter().rev().find(|s| **s < caret).copied().unwrap_or(0),
        Move::Right => p.stops(&e.text).iter().find(|s| **s > caret).copied().unwrap_or(e.text.len()),
        Move::Top => 0,
        Move::Bottom => e.text.len(),
        Move::WordLeft | Move::WordRight => {
            let mut b = p.breaks(&e.text);
            // a new line starts a word too
            b.extend(e.text.match_indices('\n').map(|(i, _)| i + 1));
            b.retain(|x| e.text.is_char_boundary(*x));
            b.sort_unstable();
            b.dedup();
            if m == Move::WordLeft {
                b.iter().rev().find(|x| **x < caret).copied().unwrap_or(0)
            } else {
                b.iter().find(|x| **x > caret).copied().unwrap_or(e.text.len())
            }
        }
        Move::Home | Move::End | Move::Up | Move::Down => {
            let lines = if single { vec![(0, e.text.len())] } else { lines_of(p, e, size, width) };
            let l = caret_line(&lines, caret);
            let (s, en) = lines[l];
            match m {
                Move::Home => s,
                Move::End => en,
                _ => {
                    let x = p.width(&e.text[s..caret], size, false);
                    let to = if m == Move::Up { l.checked_sub(1) } else { (l + 1 < lines.len()).then_some(l + 1) };
                    match to {
                        Some(t) => stop_at(p, &e.text, lines[t], size, x),
                        None if m == Move::Up => 0,
                        None => e.text.len(),
                    }
                }
            }
        }
    }
}

/// The dot a box of class `password` shows for each letter.
pub const DOT: char = '•';

/// What a box shows while an IME composes `words` in it (Japanese, Chinese, Korean): the words put
/// at the caret, over the words chosen (they will replace them), the caret at `cursor` (a byte
/// inside `words`, kept on a letter's edge), the composed part underlined. The program's `Edit` is
/// not changed: the words become its own only when the IME gives them (typed, as any letter).
pub fn composed(e: &Edit, words: &str, cursor: usize) -> Edit {
    let (a, b) = e.selection().unwrap_or((e.caret.min(e.text.len()), e.caret.min(e.text.len())));
    let (a, b) = if e.text.is_char_boundary(a) && e.text.is_char_boundary(b) { (a, b) } else { (e.text.len(), e.text.len()) };
    let mut cursor = cursor.min(words.len());
    while !words.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let text = format!("{}{}{}", &e.text[..a], words, &e.text[b..]);
    // the program's marks after the place moved along with their words; those it covered dropped
    let shift = |x: usize| if x >= b { x - (b - a) + words.len() } else { x };
    let marks = e.marks.iter().filter(|(s, t)| *t <= a || *s >= b).map(|&(s, t)| (shift(s), shift(t))).collect();
    Edit { text, caret: a + cursor, top: e.top, anchor: None, marks, scrolled: e.scrolled, composing: Some((a, a + words.len())), nowrap: e.nowrap, left: e.left }
}

/// What a box of class `password` shows: a dot for each letter (a Thai letter with its marks is
/// one), the caret, the choice and the first letter shown at the same letters. Two passwords as
/// long are drawn alike; the words themselves stay in the program's [`Edit`].
pub fn masked(p: &mut dyn Painter, e: &Edit) -> Edit {
    let stops = p.stops(&e.text);
    let at = |b: usize| stops.iter().filter(|&&s| s > 0 && s <= b).count() * DOT.len_utf8();
    // a password marks nothing (where its words are would show)
    Edit { text: DOT.to_string().repeat(stops.len().saturating_sub(1)), caret: at(e.caret), top: at(e.top), anchor: e.anchor.map(at), marks: Vec::new(), scrolled: false, composing: e.composing.map(|(a, b)| (at(a), at(b))), nowrap: e.nowrap, left: None }
}

/// The place in the words of a password box for a place among its dots.
pub fn unmasked(p: &mut dyn Painter, text: &str, dots_at: usize) -> usize {
    let stops = p.stops(text);
    stops.get(dots_at / DOT.len_utf8()).copied().unwrap_or(text.len())
}

/// The text box's font size, its inside (inset from its glass) and its line height.
pub fn metrics(r: Rect, font_size: i32) -> (f32, Rect, i32) {
    let size = if font_size > 0 { font_size as f32 * 4.0 / 3.0 } else { 15.0 };
    let line = (size * 1.7).round() as i32;
    (size, Rect::new(r.x + 12, r.y + 8, (r.w - 24).max(1), (r.h - 16).max(1)), line)
}

/// Places the caret where a click at (x, y) landed in a text box at `r`.
pub fn click(p: &mut dyn Painter, e: &mut Edit, r: Rect, font_size: i32, single: bool, x: i32, y: i32) {
    let (size, inner, line_h) = metrics(r, font_size);
    e.anchor = None;
    let from = if single { line_from(p, &e.text, e.caret, e.top, size, inner.w as f32) } else { 0 };
    let lines = if single { vec![(from, e.text.len())] } else { lines_of(p, e, size, inner.w as f32) };
    let top = if single { 0 } else { view_top(p, e, size, inner, line_h) };
    let row = if single { 0 } else { (((y - inner.y).max(0) / line_h) as usize + top).min(lines.len().saturating_sub(1)) };
    // a line that does not wrap, scrolled sideways: the click lands where its words are drawn
    let shift = if single { 0.0 } else { sideways(p, e, &lines, size, inner.w as f32) };
    // the bar under a line that does not wrap: a click left of its thumb moves the view a page left, right of it a
    // page right, as Windows' bar; the caret stays
    if !single {
        if let Some((track, thumb)) = bar_of(p, e, &lines, top, r, size, inner, line_h, shift) {
            if track.grow(2).contains(x, y) {
                if !thumb.contains(x, thumb.y) {
                    let page = (inner.w - 2).max(1) as f32 * if x < thumb.x { -1.0 } else { 1.0 };
                    let most = widest(p, e, &lines, top, inner, line_h, size) - (inner.w - 2) as f32;
                    e.left = Some((shift + page).clamp(0.0, most.max(0.0).max(shift)).round() as i32);
                }
                return;
            }
        }
    }
    e.caret = stop_at(p, &e.text, lines[row], size, (x - inner.x) as f32 + shift);
    if e.nowrap && !single {
        // the view stays where it was clicked, not brought to the caret
        e.left = Some(shift.round() as i32);
    }
    if !single {
        // the line clicked is in view where it is: the view stays, and follows the caret from here
        e.top = top;
        e.scrolled = false;
    }
}

/// The first line a text area shows (its words `size`, inside `inner`, lines `line_h` apart): from
/// `top`, the caret's line kept in view unless the view was [`scroll`]ed; never past the last page.
pub fn view_top(p: &mut dyn Painter, e: &Edit, size: f32, inner: Rect, line_h: i32) -> usize {
    let lines = lines_of(p, e, size, inner.w as f32);
    let rows = (inner.h / line_h.max(1)).max(1) as usize;
    let last = lines.len().saturating_sub(rows);
    if e.scrolled {
        return e.top.min(last);
    }
    let cl = caret_line(&lines, e.caret);
    let mut top = e.top.min(lines.len().saturating_sub(1));
    if cl < top {
        top = cl;
    } else if cl >= top + rows {
        top = cl + 1 - rows;
    }
    top
}

/// How many lines a page of the text area at `r` is: those in view less one (the last read stays
/// in sight), at least one.
pub fn page_lines(r: Rect, font_size: i32) -> i32 {
    let (_, inner, line_h) = metrics(r, font_size);
    ((inner.h / line_h.max(1)) - 1).max(1)
}

/// Scrolls the text area at `r` by `lines` (down when positive), never past its first or last page;
/// the caret stays where it is. True when the view moved (false at either end).
pub fn scroll(p: &mut dyn Painter, e: &mut Edit, r: Rect, font_size: i32, lines: i32) -> bool {
    let (size, inner, line_h) = metrics(r, font_size);
    let top = view_top(p, e, size, inner, line_h);
    let all = lines_of(p, e, size, inner.w as f32).len();
    let last = all.saturating_sub((inner.h / line_h.max(1)).max(1) as usize);
    let to = (top as i64 + lines as i64).clamp(0, last as i64) as usize;
    e.top = to;
    e.scrolled = true;
    to != top
}

/// Draws a text box: its glass, its lines (from `top`), and the caret when it has the keyboard
/// (blinking with `phase`, seconds); an empty box shows its `hint` quietly.
#[allow(clippy::too_many_arguments)]
pub fn draw(p: &mut dyn Painter, e: &Edit, r: Rect, font_size: i32, single: bool, focused: bool, phase: f32, hint: &str) -> usize {
    draw_in(p, e, r, font_size, single, focused, phase, hint, &crate::Theme::PHAI)
}

/// The same in theme `t`'s colours; the words chosen (with the keyboard) on the accent's light.
#[allow(clippy::too_many_arguments)]
pub fn draw_in(p: &mut dyn Painter, e: &Edit, r: Rect, font_size: i32, single: bool, focused: bool, phase: f32, hint: &str, t: &crate::Theme) -> usize {
    draw_box(p, e, r, r, 8.0, font_size, single, focused, phase, hint, t)
}

/// The same with the box's ring at `r` and its words in `room`, a part of it from its left (the
/// language typed sits at its right: [`crate::Live::typing`]), its corners `radius` (8, or the
/// sheet's `border-radius`).
#[allow(clippy::too_many_arguments)]
pub fn draw_box(p: &mut dyn Painter, e: &Edit, r: Rect, room: Rect, radius: f32, font_size: i32, single: bool, focused: bool, phase: f32, hint: &str, t: &crate::Theme) -> usize {
    let (size, inner, line_h) = metrics(room, font_size);
    // a one-line box with the keyboard rings in the accent; a page (a text area) only a quiet rim
    let rim = if focused { crate::rgba(t.accent.0, t.accent.1, t.accent.2, if single || !t.glass { 255 } else { 110 }) } else { crate::rgba(t.rim.0, t.rim.1, t.rim.2, if t.glass { 70 } else { 40 }) };
    let inside = crate::rgba(t.field.0, t.field.1, t.field.2, t.field_a);
    // no box at all when it is bare (its pill is a panel behind it: field_a 0); Look 2: corners of
    // 8, a ring of two in the accent while it has the keyboard (the owner, 2026-12-06)
    if t.field_a > 0 {
        let ring = if focused && single { -2.0 } else { -1.3 };
        p.round(r, radius, &mut |_, _, d| if d > ring { rim } else { inside });
    }
    let chosen = if focused { e.selection() } else { None };
    let sel = crate::rgba(t.accent.0, t.accent.1, t.accent.2, 80);
    let caret = crate::rgba(t.accent.0, t.accent.1, t.accent.2, 255);
    if single {
        // one line, its words in the middle of the box: the part that fits, scrolled sideways to
        // the caret while it has the keyboard
        let y = r.y + (r.h as f32 / 2.0 + size * 0.42).round() as i32;
        if e.text.is_empty() && !hint.is_empty() {
            // no longer than the box: a hint ran out of its edge, over what is beside it (2026-12-29)
            let hint = crate::fit(p, hint, size, false, inner.w as f32);
            p.text(&hint, size, inner.x, y, t.dim, false);
        }
        let from = if focused { line_from(p, &e.text, e.caret, e.top, size, inner.w as f32) } else { 0 };
        let to = line_to(p, &e.text, from, size, inner.w as f32);
        mark(p, e, (from, to), inner.x, y, size, t);
        if let Some((a, b)) = chosen {
            // the words chosen as Chrome shows them: a solid band in the accent, white words on it
            let (a, b) = (a.clamp(from, to), b.clamp(from, to));
            let x0 = inner.x + p.width(&e.text[from..a], size, false).round() as i32;
            let x1 = inner.x + p.width(&e.text[from..b], size, false).round() as i32;
            p.fill(Rect::new(x0 - 1, y - (size * 0.95) as i32, (x1 - x0 + 2).max(0), (size * 1.25) as i32), crate::Theme::solid(t.accent));
            p.text(&e.text[from..a], size, inner.x, y, t.text, false);
            p.text(&e.text[a..b], size, x0, y, (255, 255, 255), false);
            p.text(&e.text[b..to], size, x1, y, t.text, false);
        } else {
            p.text(&e.text[from..to], size, inner.x, y, t.text, false);
        }
        underline(p, e, (from, to), inner.x, y, size, t);
        if focused && chosen.is_none() && (phase * 2.0).fract() < 0.6 {
            let cx = inner.x + p.width(&e.text[from..e.caret.clamp(from, to)], size, false).round() as i32;
            p.fill(Rect::new(cx, y - (size * 0.95) as i32, 2, (size * 1.25) as i32), caret);
        }
        return from;
    }
    let lines = lines_of(p, e, size, inner.w as f32);
    let rows = (inner.h / line_h).max(1) as usize;
    // the caret's line kept in view, unless the view was scrolled
    let cl = caret_line(&lines, e.caret);
    let top = view_top(p, e, size, inner, line_h);
    if e.text.is_empty() && !hint.is_empty() {
        let lines = wrap(p, hint, size, inner.w as f32);
        for (i, &(a, b)) in lines.iter().enumerate().take(rows) {
            p.text(hint[a..b].trim_end(), size, inner.x, inner.y + i as i32 * line_h + (line_h as f32 * 0.7) as i32, t.dim, false);
        }
    }
    // a text area that does not wrap: scrolled sideways to keep the caret in view, each line from that place
    let shift = sideways(p, e, &lines, size, inner.w as f32);
    for (i, &(s, en)) in lines.iter().enumerate().skip(top).take(rows) {
        // a line that does not wrap: what fits of it (the rest past the box's edge is not drawn over what is beside it)
        let (s, x) = if e.nowrap { shifted(p, &e.text, (s, en), size, shift) } else { (s, 0.0) };
        let x = inner.x + x.round() as i32;
        let en = if e.nowrap { fit_end(p, &e.text, (s, en), size, (inner.x + inner.w - x) as f32) } else { en };
        let y = inner.y + (i - top) as i32 * line_h + (line_h as f32 * 0.7) as i32;
        mark(p, e, (s, en), x, y, size, t);
        if let Some((a, b)) = chosen.filter(|(a, b)| *a < en.max(s + 1) && *b > s) {
            let (a, b) = (a.clamp(s, en), b.clamp(s, en));
            let x0 = x + p.width(&e.text[s..a], size, false).round() as i32;
            let x1 = x + p.width(&e.text[s..b], size, false).round() as i32;
            p.fill(Rect::new(x0, y - (size * 0.95) as i32, (x1 - x0).max(0), (size * 1.25) as i32), sel);
        }
        p.text(&e.text[s..en], size, x, y, t.text, false);
        underline(p, e, (s, en), x, y, size, t);
        if focused && chosen.is_none() && i == cl && (phase * 2.0).fract() < 0.6 {
            let cx = x + p.width(&e.text[s..e.caret.clamp(s, en)], size, false).round() as i32;
            p.fill(Rect::new(cx, y - (size * 0.95) as i32, 2, (size * 1.25) as i32), caret);
        }
    }
    // the sideways bar of lines that do not wrap, in the padding under the last line: quiet, its thumb the rim's
    if let Some((track, thumb)) = bar_of(p, e, &lines, top, r, size, inner, line_h, shift) {
        let (a, b) = if t.glass { (36, 120) } else { (28, 110) };
        p.round(track, BAR_H as f32 / 2.0, &mut |_, _, _| crate::rgba(t.rim.0, t.rim.1, t.rim.2, a));
        p.round(thumb, BAR_H as f32 / 2.0, &mut |_, _, _| crate::rgba(t.rim.0, t.rim.1, t.rim.2, b));
    }
    top
}

/// The words an IME is composing, where they fall in the line `s..en`: a line under them in the
/// words' colour (as every IME's own window shows them).
fn underline(p: &mut dyn Painter, e: &Edit, (s, en): (usize, usize), x: i32, y: i32, size: f32, t: &crate::Theme) {
    let Some((a, b)) = e.composing.filter(|(a, b)| a < b && *a < en.max(s + 1) && *b > s) else { return };
    let (a, b) = (a.clamp(s, en), b.clamp(s, en));
    if !e.text.is_char_boundary(a) || !e.text.is_char_boundary(b) || !e.text.is_char_boundary(s) {
        return;
    }
    let x0 = x + p.width(&e.text[s..a], size, false).round() as i32;
    let x1 = x + p.width(&e.text[s..b], size, false).round() as i32;
    let thick = (size / 10.0).round().max(1.0) as i32;
    p.fill(Rect::new(x0, y + (size * 0.18).round() as i32, (x1 - x0).max(1), thick), crate::Theme::solid(t.text));
}

/// The program's marks that fall in the line `s..en` of `e`'s words (drawn from `x`, baseline `y`), lit
/// behind them: at most 64 a line, none off the text or a letter's edge.
fn mark(p: &mut dyn Painter, e: &Edit, (s, en): (usize, usize), x: i32, y: i32, size: f32, t: &crate::Theme) {
    let a = t.accent;
    for &(from, to) in e.marks.iter().filter(|(a, b)| *a < en && *b > s).take(64) {
        let (from, to) = (from.clamp(s, en), to.clamp(s, en));
        if from >= to || !e.text.is_char_boundary(from) || !e.text.is_char_boundary(to) || !e.text.is_char_boundary(s) {
            continue;
        }
        let x0 = x + p.width(&e.text[s..from], size, false).round() as i32;
        let x1 = x + p.width(&e.text[s..to], size, false).round() as i32;
        p.round(Rect::new(x0 - 1, y - (size * 0.98).round() as i32, (x1 - x0 + 2).max(2), (size * 1.32).round() as i32), 3.0, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, 96));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A painter whose letters are 10 px wide (marks none), with the plain stops and breaks.
    struct Mono;
    impl Painter for Mono {
        fn fill(&mut self, _: Rect, _: u32) {}
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
            self.width(s, size, b)
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            (plain_stops(s).len() - 1) as f32 * 10.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
    }

    /// A text area that does not wrap (a build's output): its lines are its new lines, found without measuring a
    /// letter, so 100,000 lines draw by measuring only those in view; a line wider than the box is cut at its edge
    /// (a letter's end), the caret's line kept in view.
    #[test]
    fn a_text_area_that_does_not_wrap_measures_only_what_it_shows() {
        struct Count(usize, Vec<String>);
        impl Painter for Count {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.1.push(s.to_string());
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                self.0 += 1;
                (plain_stops(s).len() - 1) as f32 * 10.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let mut text: String = (0..100_000).map(|k| format!("line {k}\n")).collect();
        text.push_str(&"ไผ่".repeat(400));
        let mut e = Edit::new(text);
        e.nowrap = true;
        let mut p = Count(0, Vec::new());
        let lines = lines_of(&mut p, &e, 15.0, 200.0);
        assert_eq!(lines.len(), 100_001);
        assert_eq!(p.0, 0, "no letter measured to find the lines");
        let r = Rect::new(0, 0, 224, 160);
        let started = std::time::Instant::now();
        let top = draw(&mut p, &e, r, 0, false, false, 0.0, "");
        assert!(started.elapsed().as_secs_f64() < 1.0, "{:?}", started.elapsed());
        assert!(top > 99_990, "the caret's line (the last) in view: {top}");
        assert!(p.0 < 200, "only the lines in view measured: {}", p.0);
        // the long Thai line with the caret at its end: its end in view (scrolled sideways), cut on a letter's
        // edge (a tone mark stays with its consonant)
        let last = p.1.last().expect("the last line drawn").clone();
        assert!(last.chars().count() < 100 && "ไผ่".repeat(400).ends_with(&last), "{last}");
        assert!(!last.starts_with('\u{0E48}'), "begun at a whole letter: {last}");
        // wrapping as before when it does
        e.nowrap = false;
        assert!(lines_of(&mut p, &e, 15.0, 200.0).len() > 100_001);
        // typed into (a SQL box): a long line runs on past the edge, the view sideways to the caret, and a click
        // lands where the letters are drawn (100 px inside: ten letters of 10 px)
        let mut e = Edit::new("abcdefghijklmnopqrstuvwxyz\nshort");
        e.nowrap = true;
        e.caret = 26;
        let r = Rect::new(0, 0, 124, 76);
        let mut p = Count(0, Vec::new());
        draw(&mut p, &e, r, 0, false, true, 0.0, "");
        assert_eq!(p.1, ["rstuvwxyz", ""], "the end of the line with the caret, the short line scrolled away with it");
        click(&mut p, &mut e, r, 0, false, 22, 12);
        assert_eq!(e.caret, 17, "the click on the r drawn first");
        assert_eq!(e.left, Some(162), "the view stays where it was clicked, not brought to the caret");
        // the caret moved by the program: the view goes back to it
        e.caret = 0;
        e.left = None;
        let mut p = Count(0, Vec::new());
        draw(&mut p, &e, r, 0, false, true, 0.0, "");
        assert_eq!(p.1, ["abcdefghij", "short"], "the caret at the start: no sideways scroll");
    }

    /// A text area that does not wrap has a sideways bar under its lines when one in view is wider than the box
    /// (Windows' horizontal scroll bar): its thumb as long as the box is of the widest line, a click beside the
    /// thumb moving the view a box's width, the wheel sideways moving it never past the start or the end, the
    /// caret staying; a key moving the caret gives the view back to it; a box that wraps, or whose lines all fit,
    /// has none.
    #[test]
    fn a_text_area_that_does_not_wrap_has_a_sideways_bar() {
        struct Words(Vec<String>);
        impl Painter for Words {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.0.push(s.to_string());
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                (plain_stops(s).len() - 1) as f32 * 10.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let mut p = Words(Vec::new());
        let r = Rect::new(0, 0, 124, 76);
        let mut e = Edit::new("abcdefghijklmnopqrstuvwxyz\nshort");
        e.nowrap = true;
        e.caret = 0;
        // the bar: in the padding under the lines, a thumb 100 * 98 / 260 long at the start
        let (track, thumb) = sideways_bar(&mut p, &e, r, 0).expect("a line wider than the box: a bar");
        assert_eq!(track, Rect::new(12, 69, 100, BAR_H));
        assert_eq!((thumb.x, thumb.w), (12, 38));
        // a click right of the thumb: a box's width along, the caret where it was
        click(&mut p, &mut e, r, 0, false, 100, 71);
        assert_eq!((e.caret, e.left), (0, Some(98)));
        draw(&mut p, &e, r, 0, false, true, 0.0, "");
        assert_eq!(p.0, ["klmnopqrs", ""], "drawn from where the view was moved, not the caret");
        let (_, thumb) = sideways_bar(&mut p, &e, r, 0).unwrap();
        assert!(thumb.x > 12, "the thumb moved along: {thumb:?}");
        // again and again: never past the end of the widest line (260 - 98)
        click(&mut p, &mut e, r, 0, false, 110, 71);
        click(&mut p, &mut e, r, 0, false, 110, 71);
        assert_eq!(e.left, Some(162));
        let (_, thumb) = sideways_bar(&mut p, &e, r, 0).unwrap();
        assert_eq!(thumb.x + thumb.w, track.x + track.w, "the thumb at the track's end");
        // a click left of the thumb: back a box's width; the wheel sideways: never before the start
        click(&mut p, &mut e, r, 0, false, 14, 71);
        assert_eq!(e.left, Some(64));
        assert!(scroll_sideways(&mut p, &mut e, r, 0, -1000.0));
        assert_eq!(e.left, Some(0));
        assert!(!scroll_sideways(&mut p, &mut e, r, 0, -10.0), "at the start already");
        assert!(scroll_sideways(&mut p, &mut e, r, 0, 1000.0));
        assert_eq!(e.left, Some(162));
        assert_eq!(e.caret, 0, "the caret stayed through it all");
        // a click on the words places the caret where they are drawn, the view staying
        click(&mut p, &mut e, r, 0, false, 22, 12);
        assert_eq!((e.caret, e.left), (17, Some(162)));
        // a key moving the caret: the view follows it again
        key(&mut p, &mut e, EditKey::Home, false, 15.0, 100.0);
        assert_eq!((e.caret, e.left), (0, None));
        p.0.clear();
        draw(&mut p, &e, r, 0, false, true, 0.0, "");
        assert_eq!(p.0, ["abcdefghij", "short"]);
        // all lines fit, or a box that wraps: no bar
        let mut fits = Edit::new("short\nlines");
        fits.nowrap = true;
        assert_eq!(sideways_bar(&mut p, &fits, r, 0), None);
        e.nowrap = false;
        assert_eq!(sideways_bar(&mut p, &e, r, 0), None);
        // a box too small for words: no bar, nothing to click
        e.nowrap = true;
        assert_eq!(sideways_bar(&mut p, &e, Rect::new(0, 0, 20, 20), 0), None);
    }

    #[test]
    fn lines_break_between_words_and_at_new_lines() {
        let mut p = Mono;
        let t = "one two three\nfour";
        let lines: Vec<&str> = wrap(&mut p, t, 15.0, 80.0).iter().map(|&(s, e)| &t[s..e]).collect();
        assert_eq!(lines, vec!["one two ", "three", "four"]);
        // a word longer than the box breaks inside it
        let t = "abcdefghijkl";
        let lines: Vec<&str> = wrap(&mut p, t, 15.0, 50.0).iter().map(|&(s, e)| &t[s..e]).collect();
        assert_eq!(lines, vec!["abcde", "fghij", "kl"]);
    }

    #[test]
    fn a_long_line_scrolls_to_the_caret_and_never_runs_past_its_box() {
        let mut p = Mono;
        // 100 px inside: 10 letters fit (the Mono painter's letters are 10 px)
        let t = "abcdefghijklmnopqrst";
        assert_eq!(line_from(&mut p, t, 3, 0, 15.0, 100.0), 0, "the caret in view: no scroll");
        let from = line_from(&mut p, t, 20, 0, 15.0, 100.0);
        assert_eq!(from, 11, "the caret at the end: the last nine letters and the caret");
        assert_eq!(line_to(&mut p, t, from, 15.0, 100.0), 20);
        assert_eq!(line_to(&mut p, t, 0, 15.0, 100.0), 10, "unscrolled: ten letters, no more");
        // keys keep the view; Home goes back to the start
        let mut e = Edit::new(t);
        e.caret = t.len();
        key(&mut p, &mut e, EditKey::Char('u'), true, 15.0, 100.0);
        assert_eq!(e.top, 12);
        key(&mut p, &mut e, EditKey::Home, true, 15.0, 100.0);
        assert_eq!((e.caret, e.top), (0, 0));
        // Thai scrolls by whole letters: never starts on a mark
        let th = "สวัสดีครับทุกท่านที่นี่";
        let from = line_from(&mut p, th, th.len(), 0, 15.0, 60.0);
        let first = th[from..].chars().next().unwrap();
        assert!(!matches!(first as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E), "starts on {first}");
    }

    #[test]
    fn the_caret_steps_over_whole_thai_letters() {
        let mut p = Mono;
        let mut e = Edit::new("ที่นี่");
        key(&mut p, &mut e, EditKey::Left, false, 15.0, 500.0);
        assert_eq!(&e.text[..e.caret], "ที่", "one stop back: before นี่ with both its marks");
        key(&mut p, &mut e, EditKey::Left, false, 15.0, 500.0);
        assert_eq!(e.caret, 0);
        key(&mut p, &mut e, EditKey::Delete, false, 15.0, 500.0);
        assert_eq!(e.text, "นี่", "Delete takes the letter with its marks");
        key(&mut p, &mut e, EditKey::End, false, 15.0, 500.0);
        key(&mut p, &mut e, EditKey::Backspace, false, 15.0, 500.0);
        assert_eq!(e.text, "นี", "Backspace takes the last mark typed");
        key(&mut p, &mut e, EditKey::Char('้'), false, 15.0, 500.0);
        assert_eq!(e.text, "นี้");
    }

    #[test]
    fn windows_keys_choose_and_go_by_words() {
        // a painter that breaks Thai words where the dictionary would: here, given by hand
        struct Words;
        impl Painter for Words {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                s.chars().count() as f32 * size
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn breaks(&mut self, s: &str) -> Vec<usize> {
                // "ไผ่ไทย ดี": after ไผ่ (9 bytes) and after the space
                let mut b = plain_breaks(s);
                if s.starts_with("ไผ่ไทย") {
                    b.push("ไผ่".len());
                }
                b
            }
        }
        let mut p = Words;
        let mut e = Edit::new("ไผ่ไทย ดี");
        e.caret = e.text.len();
        // Ctrl+←: the start of ดี, then of ไทย (a Thai word, no space before it), then of ไผ่
        key(&mut p, &mut e, EditKey::Go(Move::WordLeft), true, 15.0, 500.0);
        assert_eq!(&e.text[e.caret..], "ดี");
        key(&mut p, &mut e, EditKey::Go(Move::WordLeft), true, 15.0, 500.0);
        assert_eq!(&e.text[e.caret..], "ไทย ดี");
        // Ctrl+Shift+→: ไทย and its space chosen
        key(&mut p, &mut e, EditKey::Select(Move::WordRight), true, 15.0, 500.0);
        assert_eq!(e.selection().map(|(a, b)| &e.text[a..b]), Some("ไทย "));
        // Shift+← back one letter: the choice shrinks, then typing replaces it
        key(&mut p, &mut e, EditKey::Select(Move::Left), true, 15.0, 500.0);
        assert_eq!(e.selection().map(|(a, b)| &e.text[a..b]), Some("ไทย"));
        key(&mut p, &mut e, EditKey::Char('X'), true, 15.0, 500.0);
        assert_eq!(e.text, "ไผ่X ดี");
        // Ctrl+Backspace: the word before (ไผ่X has no break inside: all of it)
        key(&mut p, &mut e, EditKey::WordBackspace, true, 15.0, 500.0);
        assert_eq!(e.text, " ดี");
        // Ctrl+Home, Ctrl+Delete: the word after, with its space
        key(&mut p, &mut e, EditKey::Go(Move::Bottom), true, 15.0, 500.0);
        assert_eq!(e.caret, e.text.len());
        key(&mut p, &mut e, EditKey::Go(Move::Top), true, 15.0, 500.0);
        key(&mut p, &mut e, EditKey::WordDelete, true, 15.0, 500.0);
        assert_eq!(e.text, "ดี");
        // Shift+End from the start, Shift+Home back: nothing chosen any more
        key(&mut p, &mut e, EditKey::Select(Move::End), true, 15.0, 500.0);
        assert_eq!(e.selection(), Some((0, e.text.len())));
        key(&mut p, &mut e, EditKey::Select(Move::Home), true, 15.0, 500.0);
        assert_eq!(e.selection(), None);
        // on a second line: Ctrl+← stops at the line's start
        let mut e = Edit::new("ab\ncd");
        e.caret = 4;
        key(&mut p, &mut e, EditKey::Go(Move::WordLeft), false, 15.0, 500.0);
        assert_eq!(e.caret, 3);
    }

    #[test]
    fn words_chosen_are_replaced_by_what_is_typed() {
        let mut p = Mono;
        let mut e = Edit::new("th.wikipedia.org");
        e.select_all();
        assert_eq!(e.selection(), Some((0, 16)));
        key(&mut p, &mut e, EditKey::Char('p'), true, 15.0, 500.0);
        assert_eq!((e.text.as_str(), e.caret, e.selection()), ("p", 1, None), "typing replaces all of it");
        let mut e = Edit::new("ไผ่ไทย");
        key(&mut p, &mut e, EditKey::SelectAll, true, 15.0, 500.0);
        key(&mut p, &mut e, EditKey::Backspace, true, 15.0, 500.0);
        assert_eq!(e.text, "", "Backspace takes all that is chosen, no more");
        let mut e = Edit::new("abc");
        e.select_all();
        key(&mut p, &mut e, EditKey::Left, true, 15.0, 500.0);
        assert_eq!((e.caret, e.selection()), (0, None), "Left goes to the choice's start");
        e.select_all();
        click(&mut p, &mut e, Rect::new(0, 0, 300, 40), 0, true, 12 + 15, 20);
        assert_eq!((e.caret, e.selection()), (1, None), "a click places the caret and chooses nothing");
    }

    #[test]
    fn a_password_shows_a_dot_for_each_letter() {
        let mut p = Mono;
        let mut e = Edit::new("ที่ab");
        e.caret = "ที่".len();
        let m = masked(&mut p, &e);
        assert_eq!(m.text, "•••", "ที่ is one letter with its marks");
        assert_eq!(m.caret, DOT.len_utf8(), "the caret after the first dot");
        assert_eq!(unmasked(&mut p, &e.text, 2 * DOT.len_utf8()), "ที่a".len());
        assert_eq!(unmasked(&mut p, &e.text, 99), e.text.len());
        assert_eq!(masked(&mut p, &Edit::new("wxyz")).text, masked(&mut p, &Edit::new("abcd")).text);
    }

    #[test]
    fn up_down_and_clicks_keep_the_column() {
        let mut p = Mono;
        let mut e = Edit::new("abcdef\nxy\nlmnopq");
        e.caret = 4; // after abcd
        key(&mut p, &mut e, EditKey::Down, false, 15.0, 500.0);
        assert_eq!(e.caret, 9, "end of xy: the nearest");
        key(&mut p, &mut e, EditKey::Down, false, 15.0, 500.0);
        assert_eq!(&e.text[..e.caret], "abcdef\nxy\nlm");
        key(&mut p, &mut e, EditKey::Enter, true, 15.0, 500.0);
        assert!(!e.text[..e.caret].ends_with('\n'), "one line: Enter types nothing");
        let r = Rect::new(0, 0, 300, 200);
        click(&mut p, &mut e, r, 0, false, 12 + 31, 8 + 26 + 5);
        assert_eq!(&e.text[..e.caret], "abcdef\nxy", "second line, after its third column: its end");
    }

    /// IME words being composed: put at the caret (over the words chosen), the caret inside them, a
    /// line under them only, on one line and in a text area; a cursor past them or off a letter's
    /// edge kept inside; the program's words untouched; a password shows dots for them too.
    #[test]
    fn words_being_composed_are_drawn_in_the_box_underlined() {
        #[derive(Default)]
        struct Lines(Vec<Rect>, Vec<String>);
        impl Painter for Lines {
            fn fill(&mut self, r: Rect, _: u32) {
                self.0.push(r);
            }
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.1.push(s.to_string());
                s.chars().count() as f32 * 10.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 10.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let mut e = Edit::new("ab");
        e.caret = 1;
        let c = composed(&e, "かな", "か".len());
        assert_eq!((c.text.as_str(), c.caret, c.composing), ("aかなb", 1 + "か".len(), Some((1, 1 + "かな".len()))));
        assert_eq!(e.text, "ab", "the program's words wait for the IME's");
        // over the words chosen
        let mut s = Edit::new("abcd");
        s.anchor = Some(1);
        s.caret = 3;
        assert_eq!(composed(&s, "漢", 99).text, "a漢d");
        assert_eq!(composed(&s, "漢", 99).caret, 1 + "漢".len());
        assert_eq!(composed(&s, "漢", 1).caret, 1, "off a letter's edge: back to its start");
        // the line under them: drawn, as wide as they are, and below the words
        let t = crate::Theme::LIGHT;
        for single in [true, false] {
            let mut p = Lines::default();
            draw_in(&mut p, &c, Rect::new(0, 0, 400, if single { 30 } else { 200 }), 14, single, false, 0.0, "", &t);
            let under: Vec<&Rect> = p.0.iter().filter(|r| r.w == 20 && r.h <= 3).collect();
            assert_eq!(under.len(), 1, "single {single}: {:?}", p.0);
            assert!(p.1.concat().contains("aかなb"));
            let mut p = Lines::default();
            draw_in(&mut p, &e, Rect::new(0, 0, 400, if single { 30 } else { 200 }), 14, single, false, 0.0, "", &t);
            assert!(p.0.iter().all(|r| !(r.w == 20 && r.h <= 3)), "nothing composed: no line");
        }
        // a password: dots for them too, underlined as dots
        let m = masked(&mut Lines::default(), &c);
        assert_eq!(m.text.chars().count(), 4);
        assert_eq!(m.composing, Some((DOT.len_utf8(), 3 * DOT.len_utf8())));
    }

    /// A hint longer than its box: cut with an ellipsis on one line, on lines of its own in a text area, as many as there is room for.
    #[test]
    fn a_hint_stays_inside_its_box() {
        #[derive(Default)]
        struct Said(Vec<(String, i32, i32)>);
        impl Painter for Said {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, y: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.0.push((s.to_string(), x, y));
                s.chars().count() as f32 * 10.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 10.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let t = crate::Theme::LIGHT;
        let hint = "one two three four five six seven eight nine ten";
        for (single, h) in [(true, 30), (false, 90), (false, 400)] {
            let r = Rect::new(5, 5, 200, h);
            let mut p = Said::default();
            draw_in(&mut p, &Edit::new(""), r, 14, single, false, 0.0, hint, &t);
            let said: Vec<_> = p.0.iter().filter(|s| !s.0.is_empty()).collect();
            assert!(said.iter().all(|(s, x, y)| x + s.chars().count() as i32 * 10 <= r.x + r.w && *y <= r.y + r.h), "{said:?}");
            assert_eq!(said.len() > 1, !single);
            assert_eq!(said.iter().any(|s| s.0.contains("ten")), h == 400, "{said:?}");
        }
        // one that fits is said as it is
        let mut p = Said::default();
        draw_in(&mut p, &Edit::new(""), Rect::new(0, 0, 200, 30), 14, true, false, 0.0, "short", &t);
        assert!(p.0.iter().any(|s| s.0 == "short"));
    }

    /// A program's marks lit behind the words where they stand, on each line they fall on (one across
    /// a line's end on both); off the text, off a letter's edge, empty: none; a password marks nothing;
    /// typing takes them away.
    #[test]
    fn marks_are_lit_where_they_stand_until_the_words_change() {
        #[derive(Default)]
        struct Lit(Vec<Rect>, Vec<(String, i32, i32)>);
        impl Painter for Lit {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push(r);
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, y: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.1.push((s.to_string(), x, y));
                s.chars().count() as f32 * 10.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 10.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let text = "สวัสดี ประชุม\nพรุ่งนี้ประชุม";
        let a = text.find("ประชุม").unwrap();
        let b = text.rfind("ประชุม").unwrap();
        let mut e = Edit::new(text);
        e.marks = vec![(a, a + "ประชุม".len()), (b, b + "ประชุม".len()), (1, 2), (9999, 10000), (5, 5)];
        let t = crate::Theme::LIGHT;
        let mut p = Lit::default();
        draw_in(&mut p, &e, Rect::new(0, 0, 600, 300), 14, false, false, 0.0, "", &t);
        // the box's own round first (a field), then the two marks
        let marks: Vec<Rect> = p.0.iter().copied().filter(|r| r.w < 600).collect();
        assert_eq!(marks.len(), 2, "{marks:?}");
        let line1 = p.1.iter().find(|x| x.0.starts_with("สวัสดี")).unwrap().clone();
        let line2 = p.1.iter().find(|x| x.0.starts_with("พรุ่งนี้")).unwrap().clone();
        assert_eq!(marks[0].x, line1.1 + "สวัสดี ".chars().count() as i32 * 10 - 1);
        assert_eq!(marks[1].x, line2.1 + "พรุ่งนี้".chars().count() as i32 * 10 - 1);
        assert!(marks[0].y < line1.2 && marks[1].y < line2.2 && marks[0].y < marks[1].y);
        // across a line's end: lit on both lines
        let mut across = Edit::new("กข\nคง");
        across.marks = vec![(3, "กข\nค".len())];
        let mut p = Lit::default();
        draw_in(&mut p, &across, Rect::new(0, 0, 600, 300), 14, false, false, 0.0, "", &t);
        assert_eq!(p.0.iter().filter(|r| r.w < 600).count(), 2);
        // a password: its marks are not drawn (nor kept in what is drawn)
        let mut p = Lit::default();
        assert!(masked(&mut p, &e).marks.is_empty());
        // typing takes them away
        key(&mut p, &mut e, EditKey::Char('ก'), false, 14.0, 600.0);
        assert!(e.marks.is_empty());
    }
}
