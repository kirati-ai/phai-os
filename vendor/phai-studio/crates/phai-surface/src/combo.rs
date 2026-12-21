//! A combo (a `.phf` `combo` in a Phai form): a box showing the item chosen and an arrow, the
//! theme's box for typing and choosing ([`Theme::field_box`]: a capsule of glass in Phai's glass
//! theme, the text box's field in the light and dark ones); a click opens its items in a list under
//! it, on the menu's paper (over it when there is no room below),
//! the one chosen lit; a click on an item chooses it and closes the list, a click elsewhere closes
//! it. ↑ ↓ Home End move through the items (the choice itself while closed, as Windows' combo does;
//! the lit item while open), Enter chooses the lit one, the wheel scrolls a long list. Its items are
//! the program's ([`crate::Live::set_items`]) or, until it sets any, the form's (`items = [...]`,
//! which Studio writes into the control's words, one a line).
//!
//! Asked by phai-os (docs/requests.md 11; the owner, 2026-12-05: "ใส่ไปให้หมด ใน display ทำเป็น
//! combobox"): แผงควบคุม's screen size and text size.

use crate::{fit, Painter, Rect, Theme};

/// A combo's items, the one chosen, whether its list is open, the item lit in it (by the keys) and
/// the first item shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Combo {
    pub items: Vec<String>,
    pub chosen: Option<usize>,
    pub open: bool,
    pub lit: Option<usize>,
    pub top: usize,
    /// A colour square before each item's words, in the list and on the box (a category's colour, Outlook's
    /// 25; จดหมายไผ่, 2026-12-11); an item past them has none; empty: none at all.
    pub swatches: Vec<crate::Rgb>,
    /// A picture before each item's words, in the list and on the box, drawn at its own size (at most the row's
    /// height: a taller one is not drawn): a border's line style as Word draws it (เอกสารไผ่, 2026-12-14); empty: none.
    pub pictures: Vec<crate::Picture>,
    /// Words can be typed in its box as well as an item chosen (Windows' DropDown; a `.phf` combo's `editable`).
    pub editable: bool,
    /// The words typed in its box (an editable combo), shown while no item is chosen; None: none typed.
    pub words: Option<String>,
}

/// A row's picture drawn at `x` in the middle of `row` (none, or one too tall for it: nothing); how far it takes.
fn row_picture(p: &mut dyn Painter, c: &Combo, i: usize, x: i32, row: Rect) -> i32 {
    match c.pictures.get(i).filter(|q| q.h as i32 <= row.h && q.w > 0 && q.rgba.len() >= q.w * q.h * 4) {
        Some(q) => {
            p.image(&q.rgba, q.w, q.h, Rect::new(x, row.y + (row.h - q.h as i32) / 2, q.w as i32, q.h as i32));
            q.w as i32 + 10
        }
        None => 0,
    }
}

/// How much of the box's right its arrow takes: a click there opens the list of an editable combo.
pub const ARROW: i32 = 38;
/// An item's height in the open list.
pub const ROW: i32 = 32;
/// At most this many items show at once; more scroll.
pub const MOST: usize = 8;

impl Combo {
    pub fn new(items: Vec<String>) -> Combo {
        Combo { items, ..Combo::default() }
    }

    /// The item chosen, if any.
    pub fn chosen_item(&self) -> Option<&str> {
        self.items.get(self.chosen?).map(String::as_str)
    }

    /// The words its box shows: the item chosen, else those typed (an editable combo).
    pub fn shown_words(&self) -> Option<&str> {
        self.chosen_item().or(self.words.as_deref())
    }

    /// An editable combo's words typed: `f` changes them (from those shown); the item of the same words chosen, or
    /// none. What it says: the item chosen now, when that changed; None when its choice is as it was.
    pub fn type_words(&mut self, f: impl FnOnce(&mut String)) -> Option<Option<usize>> {
        let mut w = self.shown_words().unwrap_or_default().to_string();
        f(&mut w);
        let was = self.chosen;
        self.chosen = self.items.iter().position(|i| *i == w);
        self.words = Some(w);
        // the list follows the words: the item that begins so lit
        if self.open {
            let typed = self.words.as_deref().unwrap_or_default().to_lowercase();
            self.lit = self.items.iter().position(|i| !typed.is_empty() && i.to_lowercase().starts_with(&typed)).or(self.lit);
            self.keep_in_view();
        }
        (was != self.chosen).then_some(self.chosen)
    }

    /// Opens the list, the item chosen lit and in view.
    pub fn open(&mut self) {
        self.open = true;
        self.lit = self.chosen.or(if self.items.is_empty() { None } else { Some(0) });
        self.keep_in_view();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.lit = None;
    }

    /// How many items show at once.
    pub fn shown(&self) -> usize {
        self.items.len().clamp(1, MOST)
    }

    fn keep_in_view(&mut self) {
        let n = self.shown();
        if let Some(i) = self.lit {
            if i < self.top {
                self.top = i;
            } else if i >= self.top + n {
                self.top = i + 1 - n;
            }
        }
        self.top = self.top.min(self.items.len().saturating_sub(n));
    }

    /// Scrolls the open list `by` items, never past either end.
    pub fn scroll(&mut self, by: i32) {
        let last = self.items.len().saturating_sub(self.shown()) as i32;
        self.top = (self.top as i32 + by).clamp(0, last.max(0)) as usize;
    }
}

/// Where the open list goes for a combo at `r` in the form's `area`: under it, as wide, its items'
/// height; over it when it does not fit below but does above.
pub fn list_rect(r: Rect, c: &Combo, area: Rect) -> Rect {
    let h = c.shown() as i32 * ROW + 8;
    let below = Rect::new(r.x, r.bottom() + 4, r.w, h);
    if below.bottom() > area.bottom() && r.y - 4 - h >= area.y {
        Rect::new(r.x, r.y - 4 - h, r.w, h)
    } else {
        below
    }
}

/// The item at (x, y) in the open list at `l`, if any.
pub fn hit(l: Rect, c: &Combo, x: i32, y: i32) -> Option<usize> {
    if !l.contains(x, y) || y < l.y + 4 {
        return None;
    }
    let i = c.top + ((y - l.y - 4) / ROW) as usize;
    (i < c.items.len() && i < c.top + c.shown()).then_some(i)
}

/// What a key did to a combo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDid {
    /// Not the combo's key.
    Nothing,
    /// Taken: the lit item moved in the open list.
    Moved,
    /// The choice changed to this item (closed: ↑ ↓; open: Enter).
    Chose(usize),
}

/// A key for the combo: closed, ↑ ↓ Home End change the choice at once; open, they move the lit
/// item and Enter chooses it and closes the list.
pub fn key(c: &mut Combo, k: crate::EditKey) -> KeyDid {
    use crate::EditKey as K;
    if c.items.is_empty() {
        return if matches!(k, K::Up | K::Down | K::Home | K::End) { KeyDid::Moved } else { KeyDid::Nothing };
    }
    let last = c.items.len() - 1;
    let from = if c.open { c.lit } else { c.chosen };
    let to = match (k, from) {
        (K::Down, None) | (K::Up, None) | (K::Home, _) => 0,
        (K::Down, Some(i)) => (i + 1).min(last),
        (K::Up, Some(i)) => i.saturating_sub(1),
        (K::End, _) => last,
        (K::Enter, Some(i)) if c.open => {
            c.chosen = Some(i);
            c.close();
            return KeyDid::Chose(i);
        }
        _ => return KeyDid::Nothing,
    };
    if c.open {
        c.lit = Some(to);
        c.keep_in_view();
        KeyDid::Moved
    } else if c.chosen == Some(to) {
        KeyDid::Moved
    } else {
        c.chosen = Some(to);
        KeyDid::Chose(to)
    }
}

/// The closed combo in `r`: the theme's box for choosing ([`Theme::field_box`]: Phai's glass
/// capsule in the glass theme, the text box's field in every other), the item chosen (else `hint`,
/// quietly) and a small arrow on the right, pointing up while the list is open.
pub fn draw(p: &mut dyn Painter, r: Rect, c: &Combo, focused: bool, hint: &str, swell: f32, t: &Theme) {
    draw_box(p, r, c, focused, hint, swell, 8.0, t);
}

/// [`draw`] with the box's corners `radius` (a sheet's `border-radius`; the glass capsule is round
/// whatever it says).
#[allow(clippy::too_many_arguments)]
pub fn draw_box(p: &mut dyn Painter, r: Rect, c: &Combo, focused: bool, hint: &str, swell: f32, radius: f32, t: &Theme) {
    t.field_box(p, r, radius, focused || c.open, swell);
    let size = 14.0;
    let room = (r.w - 44) as f32;
    // the words on the box's own colour, kept readable (glass: the theme's words, made for it)
    let (text, dim) = if t.glass { (t.text, t.dim) } else { (t.readable(t.text, t.field, 4.5), t.readable(t.dim, t.field, 3.0)) };
    let sw = c.chosen.and_then(|i| c.swatches.get(i)).copied();
    let (x, room) = if let Some(col) = sw {
        swatch(p, Rect::new(r.x + 14, r.y + (r.h - 14) / 2, 14, 14), col);
        (r.x + 36, room - 20.0)
    } else {
        (r.x + 16, room)
    };
    let took = c.chosen.map(|i| row_picture(p, c, i, x, r)).unwrap_or(0);
    let (x, room) = (x + took, room - took as f32);
    let (words, ink) = match c.shown_words() {
        Some(s) => (fit(p, s, size, false, room), text),
        None => (fit(p, hint, size, false, room), dim),
    };
    let w = p.text(&words, size, x, crate::baseline(r, size), ink, false);
    // an editable combo with the keyboard: the caret after its words, as a text box's
    if c.editable && focused && !c.open {
        let typed = c.shown_words().is_some();
        let cx = if typed { x + w.round() as i32 + 1 } else { x };
        p.fill(Rect::new(cx.min(r.right() - 30), r.y + (r.h - 16) / 2, 1, 16), crate::rgba(text.0, text.1, text.2, 255));
    }
    // the arrow: a small triangle, its rows one pixel each
    let (cx, cy) = (r.right() - 22, r.y + r.h / 2);
    for i in 0..4 {
        let w = 9 - 2 * i;
        let y = if c.open { cy + 1 - i } else { cy - 2 + i };
        p.fill(Rect::new(cx - w / 2, y, w, 1), crate::rgba(text.0, text.1, text.2, 220));
    }
}

/// The open list at `l`: the menu's paper (glass over it in the glass theme), the items shown from
/// `top`, the one chosen in the accent, the lit one lighter, a thin bar when there are more than show.
pub fn draw_open(p: &mut dyn Painter, l: Rect, c: &Combo, t: &Theme) {
    // the menu's paper first, so the controls under the open list do not show through its glass
    let m = t.menu;
    p.round(l, 12.0, &mut |_, _, _| crate::rgba(m.0, m.1, m.2, 255));
    if t.glass {
        p.glass(l, 12.0, 0.7, 0.12);
        let rim = crate::look::rim(70);
        p.round(l, 12.0, &mut |_, _, d| if d > -1.2 { rim } else { 0 });
    } else {
        // a light or dark theme: its paper, as its menus, a thin rim round it
        p.round(l, 12.0, &mut |_, _, d| if d > -1.2 { crate::rgba(t.rim.0, t.rim.1, t.rim.2, 70) } else { 0 });
    }
    let ink = if t.glass { t.text } else { t.readable(t.text, m, 4.5) };
    let n = c.shown();
    let bar = c.items.len() > n;
    let w = if bar { l.w - 14 } else { l.w - 8 };
    for (i, item) in c.items.iter().enumerate().skip(c.top).take(n) {
        let y = l.y + 4 + (i - c.top) as i32 * ROW;
        let row = Rect::new(l.x + 4, y + 1, w, ROW - 2);
        let chosen = c.chosen == Some(i);
        if chosen {
            let a = t.accent;
            p.round(row, 8.0, &mut |_, _, _| crate::rgba(a.0, a.1, a.2, 90));
        } else if c.lit == Some(i) {
            p.round(row, 8.0, &mut |_, _, _| t.lit(70));
        }
        let mut x = row.x + 12;
        if let Some(&col) = c.swatches.get(i) {
            swatch(p, Rect::new(x, row.y + (row.h - 14) / 2, 14, 14), col);
            x += 22;
        }
        x += row_picture(p, c, i, x, row);
        let s = fit(p, item, 14.0, false, (row.right() - x - 12) as f32);
        p.text(&s, 14.0, x, crate::baseline(row, 14.0), ink, false);
    }
    if bar {
        let all = c.items.len() as f32;
        let track = Rect::new(l.right() - 7, l.y + 6, 3, l.h - 12);
        let th = ((track.h as f32 * n as f32 / all) as i32).max(16).min(track.h);
        let ty = track.y + ((track.h - th) as f32 * c.top as f32 / (all - n as f32).max(1.0)) as i32;
        p.round(Rect::new(track.x, ty, track.w, th), 1.5, &mut |_, _, _| t.lit(90));
    }
}

/// A colour square of an item, its rim the colour darker, so a light one shows on light paper.
fn swatch(p: &mut dyn Painter, sq: Rect, c: crate::Rgb) {
    p.round(sq, 3.0, &mut |_, _, d| if d > -1.2 { crate::rgba(c.0 / 2, c.1 / 2, c.2 / 2, 200) } else { crate::rgba(c.0, c.1, c.2, 255) });
}

#[cfg(test)]
mod tests {
    /// An editable combo: words typed from those shown (the item chosen first), the item of those words chosen,
    /// none when they are no item; the open list lights the item they begin; Thai words as typed.
    #[test]
    fn an_editable_combo_takes_words_typed() {
        let mut c = super::Combo::new(vec!["ชื่อ".into(), "ชื่อเล่น".into(), "Name".into()]);
        c.editable = true;
        c.chosen = Some(0);
        assert_eq!(c.type_words(|w| w.push_str("เล่น")), Some(Some(1)), "from the item shown: another item");
        assert_eq!(c.shown_words(), Some("ชื่อเล่น"));
        assert_eq!(c.type_words(|w| w.push('x')), Some(None), "no item of those words");
        assert_eq!(c.shown_words(), Some("ชื่อเล่นx"));
        assert_eq!(c.type_words(|w| w.push('y')), None, "still none: no change of choice");
        c.type_words(|w| w.clear());
        assert_eq!(c.shown_words(), Some(""));
        c.open();
        c.type_words(|w| w.push_str("na"));
        assert_eq!(c.lit, Some(2), "the item they begin lit, any case");
        assert_eq!(c.chosen, None);
    }

    use super::*;
    use crate::EditKey as K;

    fn sizes() -> Combo {
        Combo::new(["ตามจอ", "100%", "125%", "150%", "175%", "200%", "225%", "250%", "300%", "350%"].iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn closed_the_arrows_change_the_choice_at_once() {
        let mut c = sizes();
        assert_eq!(key(&mut c, K::Down), KeyDid::Chose(0));
        assert_eq!(key(&mut c, K::Down), KeyDid::Chose(1));
        assert_eq!(key(&mut c, K::End), KeyDid::Chose(9));
        assert_eq!(key(&mut c, K::Down), KeyDid::Moved, "at the end: still the combo's, no change");
        assert_eq!(key(&mut c, K::Home), KeyDid::Chose(0));
        assert_eq!(key(&mut c, K::Char('a')), KeyDid::Nothing);
        assert_eq!(key(&mut c, K::Enter), KeyDid::Nothing, "Enter on a closed combo is the program's");
    }

    #[test]
    fn open_the_arrows_light_an_item_and_enter_chooses_it() {
        let mut c = sizes();
        c.chosen = Some(5);
        c.open();
        assert_eq!((c.lit, c.top), (Some(5), 0), "the chosen item lit, in view");
        for _ in 0..4 {
            assert_eq!(key(&mut c, K::Down), KeyDid::Moved);
        }
        assert_eq!((c.lit, c.top, c.chosen), (Some(9), 2, Some(5)), "scrolled, the choice not yet changed");
        assert_eq!(key(&mut c, K::Enter), KeyDid::Chose(9));
        assert!(!c.open && c.chosen == Some(9));
    }

    #[test]
    fn the_list_opens_below_or_above_and_finds_its_items() {
        let mut c = sizes();
        let area = Rect::new(0, 0, 800, 600);
        let r = Rect::new(100, 100, 200, 36);
        let l = list_rect(r, &c, area);
        assert_eq!(l, Rect::new(100, 140, 200, 8 * ROW + 8), "below, eight items");
        let low = Rect::new(100, 540, 200, 36);
        assert!(list_rect(low, &c, area).bottom() <= low.y, "no room below: above");
        assert_eq!(hit(l, &c, 150, l.y + 4 + ROW + 3), Some(1));
        c.scroll(5);
        assert_eq!(c.top, 2, "never past the last");
        assert_eq!(hit(l, &c, 150, l.y + 4 + 3), Some(2));
        assert_eq!(hit(l, &c, 150, l.y + 1), None, "the list's rim");
        let few = Combo::new(vec!["a".into(), "b".into()]);
        assert_eq!(list_rect(r, &few, area).h, 2 * ROW + 8, "as tall as its items");
        assert_eq!(hit(list_rect(r, &few, area), &few, 150, 140 + 4 + 2 * ROW + 2), None);
    }

    /// A form's combo (a `.phf` `combo`, Phai OS's and phai-app's forms) is the theme's field as
    /// the text box beside it, in the light and dark themes; its sheet's `background` changes it
    /// and its words stay readable on it; glass in Phai's own theme.
    #[test]
    fn a_form_s_combo_is_its_theme_s_field() {
        use crate::{Control, Form, Kind, Live, Pixels};
        struct Px(Pixels, usize, Vec<(String, (u8, u8, u8))>);
        impl Painter for Px {
            fn fill(&mut self, r: Rect, c: u32) {
                self.0.fill(r, c);
            }
            fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.round(r, radius, paint);
            }
            fn glass(&mut self, r: Rect, radius: f32, dark: f32, glow: f32) {
                self.1 += 1;
                self.0.glass(r, radius, dark, glow);
            }
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, c: (u8, u8, u8), _: bool) -> f32 {
                self.2.push((s.to_string(), c));
                s.chars().count() as f32 * 7.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        const fn ctl(kind: Kind, id: &'static str, text: &'static str, y: i32) -> Control<'static> {
            Control { kind, id, text, bounds: [10, y, 300, 32], anchor: 0, class: "", image: "", font_size: 0, bold: false, on_click: "" }
        }
        static F: Form<'static> = Form { name: "F", title: "", size: [320, 100], controls: &[ctl(Kind::Edit, "name", "", 10), ctl(Kind::Combo, "lang", "ไทย\nอังกฤษ", 56)] };
        let area = Rect::new(0, 0, 320, 100);
        let rgb = |c: u32| (((c >> 16) & 255) as u8, ((c >> 8) & 255) as u8, (c & 255) as u8);
        for t in Theme::ALL {
            for css in [None, Some("combo { background: #000000; }")] {
                let mut live = Live { theme: t, css: css.map(|c| std::sync::Arc::new(crate::sheet::Sheet::parse(c).unwrap())), ..Live::default() };
                let mut c = Combo::new(vec!["ไทย".into(), "อังกฤษ".into()]);
                c.chosen = Some(1);
                live.combos.insert("lang".into(), c);
                let mut p = Px(Pixels::new(320, 100, 1.0), 0, Vec::new());
                p.0.fill(area, Theme::solid(t.window));
                crate::draw(&mut p, &F, area, &live, None);
                let (edit, combo) = (rgb(p.0.at(160, 26)), rgb(p.0.at(160, 72)));
                let ink = p.2.iter().find(|w| w.0 == "อังกฤษ").expect("the choice drawn").1;
                let how = format!("{} {css:?}", t.name);
                assert!(crate::theme::contrast(ink, combo) >= 4.5, "{how}: its words {ink:?} on {combo:?}");
                if t.glass {
                    assert!(p.1 > 0, "{how}: Phai's glass");
                } else {
                    assert_eq!(p.1, 0, "{how}: no glass");
                    if css.is_none() {
                        assert_eq!(combo, edit, "{how}: the same box as the text box");
                    } else {
                        assert_eq!(combo, (0, 0, 0), "{how}: its sheet's background");
                    }
                }
            }
        }
    }

    /// A choice of colours (Outlook's Color Categories, จดหมายไผ่ 2026-12-11): each item in the open list has its
    /// colour square left of its words, the box shows the chosen one's; an item past the squares has none, and a
    /// combo without them draws its words where it always did.
    #[test]
    fn items_may_have_colour_squares() {
        #[derive(Default)]
        struct Seen(Vec<(Rect, u32)>, Vec<(String, i32)>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, _: f32, f: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push((r, f(r.x, r.y, -5.0)));
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.1.push((s.to_string(), x));
                s.chars().count() as f32 * 7.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let colour = |p: &Seen, c: (u8, u8, u8)| p.0.iter().find(|(_, k)| *k == crate::rgba(c.0, c.1, c.2, 255)).map(|(r, _)| *r);
        let word_x = |p: &Seen, w: &str| p.1.iter().find(|(s, _)| s == w).map(|(_, x)| *x).expect(w);
        let mut c = Combo::new(vec!["แดง".into(), "พีช".into(), "ไม่มีสี".into()]);
        c.swatches = vec![(220, 38, 38), (251, 146, 110)];
        c.chosen = Some(1);
        let r = Rect::new(10, 10, 200, 32);
        let mut p = Seen::default();
        draw(&mut p, r, &c, false, "", 0.0, &Theme::LIGHT);
        let sq = colour(&p, (251, 146, 110)).expect("the chosen one's square on the box");
        assert!(r.contains(sq.x, sq.y) && sq.right() < word_x(&p, "พีช"), "inside the box, before the words");
        c.open();
        let l = list_rect(r, &c, Rect::new(0, 0, 400, 400));
        let mut p = Seen::default();
        draw_open(&mut p, l, &c, &Theme::LIGHT);
        let red = colour(&p, (220, 38, 38)).expect("the first item's square");
        assert!(l.contains(red.x, red.y) && red.y < l.y + ROW && red.right() < word_x(&p, "แดง"));
        assert!(colour(&p, (251, 146, 110)).is_some_and(|q| q.y >= l.y + ROW), "the second's in its row");
        assert_eq!(word_x(&p, "ไม่มีสี"), l.x + 4 + 12, "past the squares: no square, its words where they were");
        // none at all: as before
        let plain = Combo { swatches: Vec::new(), ..c.clone() };
        let mut p = Seen::default();
        draw_open(&mut p, l, &plain, &Theme::LIGHT);
        assert_eq!(word_x(&p, "แดง"), l.x + 4 + 12);
    }

    /// Items may have pictures (a border's line styles): each drawn before its words in the list and on the box; one
    /// taller than a row, or of too few pixels, is not drawn and its words stay where they were.
    #[test]
    fn items_may_have_pictures() {
        #[derive(Default)]
        struct Seen(Vec<Rect>, Vec<(String, i32)>);
        impl Painter for Seen {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.1.push((s.to_string(), x));
                s.chars().count() as f32 * 7.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn image(&mut self, _: &[u8], _: usize, _: usize, dest: Rect) {
                self.0.push(dest);
            }
        }
        let line = crate::Picture::new(60, 12, vec![0u8; 60 * 12 * 4]);
        let tall = crate::Picture::new(10, 90, vec![0u8; 10 * 90 * 4]);
        let mut c = Combo::new(vec!["เส้นเดี่ยว".into(), "สูงเกิน".into(), "ไม่มีภาพ".into()]);
        c.pictures = vec![line.clone(), tall];
        c.chosen = Some(0);
        let r = Rect::new(10, 10, 220, 32);
        let mut p = Seen::default();
        draw_box(&mut p, r, &c, false, "", 0.0, 8.0, &Theme::LIGHT);
        assert_eq!(p.0.len(), 1, "the chosen one's picture on the box");
        assert!(p.0[0].right() < p.1.iter().find(|w| w.0 == "เส้นเดี่ยว").unwrap().1, "before its words");
        c.open();
        let l = list_rect(r, &c, Rect::new(0, 0, 400, 400));
        let mut p = Seen::default();
        draw_open(&mut p, l, &c, &Theme::LIGHT);
        assert_eq!(p.0.len(), 1, "the tall one not drawn");
        let x = |w: &str| p.1.iter().find(|s| s.0 == w).unwrap().1;
        assert_eq!((x("สูงเกิน"), x("ไม่มีภาพ")), (l.x + 16, l.x + 16));
        assert!(x("เส้นเดี่ยว") >= l.x + 16 + 60);
    }
}
