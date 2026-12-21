//! A control the program draws itself on Linux - WinForms' Paint event and its PaintEventArgs, the same calls
//! as on Windows (`crate::paint`). A panel or a picture whose `paint` event is set is drawn by the program's
//! method when it is first shown, when its size changes, and when `invalidate()` asks.
//!
//! The method runs on the program's thread and the window draws on its own, so what the method draws is kept as
//! a list of orders ([`Drawing`]) and drawn from there as often as the window needs: a window moved, a menu
//! opened over it or a caret blinking runs none of the program's code. Places and sizes are the control's own,
//! in the form's units (its top left `0, 0`); on a screen at 200 % words and pictures are drawn at the screen's
//! own pixels.
//!
//! What if:
//! - `invalidate()` is called a thousand times in one method: drawn once, after it;
//! - the control is hidden, or on a page not shown: drawn when it is shown;
//! - a picture whose bytes are fewer than its size says, or of no size: not drawn;
//! - a picture placed far larger than its control (zoomed in): only the part seen is made, so it takes no more
//!   memory than the control's own pixels;
//! - drawn outside the control: cut at its edges.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use phai_surface::{Painter, Rect, Rgb};

use crate::os::win::HWND;

/// What a Paint method draws on - WinForms' PaintEventArgs with its Graphics.
pub struct PaintEventArgs {
    /// The control's size.
    pub width: i32,
    pub height: i32,
    /// The size of its words, in pixels.
    size: f32,
    bold: bool,
    orders: RefCell<Vec<Order>>,
}

enum Order {
    Fill(Rect, u32),
    Line(i32, i32, i32, i32, u32),
    Text { text: String, x: i32, y: i32, size: f32, bold: bool, color: Rgb },
    Centred { text: String, size: f32, bold: bool, color: Rgb },
    Icon(&'static str, Rect, Rgb),
    Pixels(Pixels),
}

/// A picture to draw: its pixels as they came (blue, green, red, alpha), its size, its place.
struct Pixels {
    bgra: Vec<u8>,
    w: usize,
    h: usize,
    place: Rect,
    alpha: bool,
    /// As last made for the screen: the part seen, the scale, its pixels (red, green, blue, alpha).
    made: Mutex<Option<(Rect, f32, Arc<Made>)>>,
}

struct Made {
    rgba: Vec<u8>,
    w: usize,
    h: usize,
}

fn css_color(css: &str) -> phai_theme::Color {
    phai_theme::parse_color(css).unwrap_or(phai_theme::Color::rgb(0, 0, 0))
}

fn ink(css: &str) -> u32 {
    let c = css_color(css);
    phai_surface::rgba(c.r, c.g, c.b, c.a)
}

fn words(css: &str) -> Rgb {
    let c = css_color(css);
    (c.r, c.g, c.b)
}

/// How tall a line of words `size` pixels is (Thai's marks above and below have their room), and where its
/// baseline lies in it.
fn line_of(size: f32) -> (i32, i32) {
    ((size * 1.5).round() as i32, (size * 1.1).round() as i32)
}

impl PaintEventArgs {
    /// For a control `width` by `height` whose font is `font_size` points (0: the form's).
    pub(crate) fn new(width: i32, height: i32, font_size: i32, bold: bool) -> PaintEventArgs {
        let size = if font_size > 0 { font_size as f32 * 4.0 / 3.0 } else { 14.0 };
        PaintEventArgs { width, height, size, bold, orders: RefCell::default() }
    }

    fn put(&self, o: Order) {
        self.orders.borrow_mut().push(o);
    }

    /// The whole control in one colour - `#2a2a2c`, `white`, the colours of CSS.
    pub fn clear(&self, css: &str) {
        // nothing drawn before is seen any more
        if css_color(css).a == 255 {
            self.orders.borrow_mut().clear();
        }
        self.fill_rect(0, 0, self.width, self.height, css);
    }

    pub fn fill_rect(&self, x: i32, y: i32, w: i32, h: i32, css: &str) {
        if w > 0 && h > 0 {
            self.put(Order::Fill(Rect::new(x, y, w, h), ink(css)));
        }
    }

    /// A line one pixel wide.
    pub fn draw_line(&self, x1: i32, y1: i32, x2: i32, y2: i32, css: &str) {
        self.put(Order::Line(x1, y1, x2, y2, ink(css)));
    }

    /// A rectangle's edge, one pixel wide, inside `x, y, w, h`.
    pub fn draw_rect(&self, x: i32, y: i32, w: i32, h: i32, css: &str) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, css);
        self.fill_rect(x, y + h - 1, w, 1, css);
        self.fill_rect(x, y, 1, h, css);
        self.fill_rect(x + w - 1, y, 1, h, css);
    }

    fn size_of(&self, text: &str, bold: bool) -> (i32, i32) {
        let mut widest = 0.0f32;
        crate::drawn::measure(&mut |p| widest = text.split('\n').map(|l| p.width(l, self.size, bold)).fold(0.0, f32::max));
        (widest.ceil() as i32, line_of(self.size).0 * text.split('\n').count() as i32)
    }

    /// How wide and high `text` is in the control's font - `TextRenderer.MeasureText`.
    pub fn text_size(&self, text: &str) -> (i32, i32) {
        self.size_of(text, self.bold)
    }

    /// As [`Self::text_size`], in the bold of the control's font.
    pub fn text_size_bold(&self, text: &str) -> (i32, i32) {
        self.size_of(text, true)
    }

    /// Words in the control's font, their top left at `x, y`.
    pub fn draw_text(&self, text: &str, x: i32, y: i32, css: &str) {
        self.put(Order::Text { text: text.into(), x, y, size: self.size, bold: self.bold, color: words(css) });
    }

    /// As [`Self::draw_text`], in the bold of the control's font.
    pub fn draw_text_bold(&self, text: &str, x: i32, y: i32, css: &str) {
        self.put(Order::Text { text: text.into(), x, y, size: self.size, bold: true, color: words(css) });
    }

    /// Words centred in the control - "Connecting..." - their lines kept, long ones wrapped inside a margin,
    /// the block in the middle.
    pub fn draw_text_centered(&self, text: &str, css: &str) {
        if !text.is_empty() {
            self.put(Order::Centred { text: text.into(), size: self.size, bold: self.bold, color: words(css) });
        }
    }

    /// The icon of a glyph (`phai_ui::glyph::KEY`), `size` square, its top left at `x, y`: Phai's own icon of
    /// that meaning, as a button's on Linux; nothing where Phai has none.
    pub fn draw_glyph(&self, glyph: u16, x: i32, y: i32, size: i32, css: &str) {
        if let Some(name) = crate::os::menu::icon_of(glyph).filter(|_| size > 0) {
            self.put(Order::Icon(name, Rect::new(x, y, size, size), words(css)));
        }
    }

    /// A picture of `size` (width, height) pixels, 4 bytes each (blue, green, red, unused - what a screen
    /// capture gives), drawn into `place` (x, y, w, h): shrunk smoothly, grown as it is.
    pub fn draw_pixels(&self, bgra: &[u8], size: (i32, i32), place: (i32, i32, i32, i32)) {
        self.pixels(bgra, size, place, false);
    }

    /// As [`Self::draw_pixels`], the picture's own transparency kept (its fourth byte) - a mouse pointer, an
    /// icon over what is drawn already.
    pub fn draw_pixels_alpha(&self, bgra: &[u8], size: (i32, i32), place: (i32, i32, i32, i32)) {
        self.pixels(bgra, size, place, true);
    }

    fn pixels(&self, bgra: &[u8], (w, h): (i32, i32), (x, y, pw, ph): (i32, i32, i32, i32), alpha: bool) {
        if w <= 0 || h <= 0 || pw <= 0 || ph <= 0 {
            return;
        }
        let (w, h) = (w as usize, h as usize);
        let Some(need) = w.checked_mul(h).and_then(|n| n.checked_mul(4)).filter(|n| *n <= bgra.len()) else { return };
        self.put(Order::Pixels(Pixels { bgra: bgra[..need].to_vec(), w, h, place: Rect::new(x, y, pw, ph), alpha, made: Mutex::new(None) }));
    }

    /// Where a picture of `pw` x `ph` fits the control whole, its shape kept and centred: `(x, y, w, h)` -
    /// never larger than it is.
    pub fn fit(&self, pw: i32, ph: i32) -> (i32, i32, i32, i32) {
        fit(self.width, self.height, pw, ph)
    }
}

/// Where `pw` x `ph` fits `cw` x `ch` whole, its shape kept, centred, never grown.
pub fn fit(cw: i32, ch: i32, pw: i32, ph: i32) -> (i32, i32, i32, i32) {
    if pw <= 0 || ph <= 0 || cw <= 0 || ch <= 0 {
        return (0, 0, 0, 0);
    }
    let s = (cw as f64 / pw as f64).min(ch as f64 / ph as f64).min(1.0);
    let (w, h) = ((pw as f64 * s).round() as i32, (ph as f64 * s).round() as i32);
    ((cw - w) / 2, (ch - h) / 2, w, h)
}

thread_local! {
    /// What the Paint method that runs now draws on ([`draw_now`]).
    static NOW: RefCell<Option<Rc<PaintEventArgs>>> = const { RefCell::new(None) };
}

/// Runs `f` each time control `h` is to be drawn - its Paint.
pub fn on_paint(h: HWND, mut f: impl FnMut(&PaintEventArgs) + 'static) {
    crate::os::form::on(h, "paint", move || {
        let now = NOW.with(|n| n.borrow().clone());
        if let Some(e) = now {
            f(&e);
        }
    });
    crate::os::form::repaint(h);
}

/// What `run` (control's Paint method) draws on a control of this size: kept, to be drawn by the window.
pub(crate) fn draw_now(e: PaintEventArgs, run: impl FnOnce()) -> Drawing {
    let e = Rc::new(e);
    NOW.with(|n| *n.borrow_mut() = Some(e.clone()));
    run();
    NOW.with(|n| n.borrow_mut().take());
    let orders = std::mem::take(&mut *e.orders.borrow_mut());
    Drawing(orders)
}

/// Runs the Paint of window `win`'s controls that are to be drawn ([`crate::os::form::repaint`]) and seen now,
/// each once; one hidden, or of no size, waits until it is seen. True when any ran. A Paint that asks for itself
/// again is drawn at the window's next turn: a picture that moves, not a method without end.
pub(crate) fn run(win: u32) -> bool {
    let mine: Vec<(u32, String)> = crate::os::form::WORLD.with(|w| {
        let w = w.borrow();
        w.repaint.iter().filter_map(|h| w.ctls.get(*h as usize - 1).filter(|c| c.window == win).map(|c| (*h, c.id.clone()))).collect()
    });
    if mine.is_empty() {
        return false;
    }
    crate::os::form::set_at(win);
    let seen = crate::os::form::with_live(|l| {
        let gone = l.out_of_sight();
        mine.into_iter().filter(|(_, id)| !l.hidden.contains(id) && !gone.contains(id.as_str())).collect::<Vec<_>>()
    });
    let mut ran = false;
    for (h, id) in seen {
        let c = crate::os::ctl::Panel(HWND(h));
        let (w, hh) = c.client_size();
        if w <= 0 || hh <= 0 {
            continue;
        }
        crate::os::form::WORLD.with(|w| w.borrow_mut().repaint.remove(&h));
        let (size, bold) = crate::os::form::with_ctl(HWND(h), |c| (c.font_size, c.bold)).unwrap_or_default();
        let drawing = draw_now(PaintEventArgs::new(w, hh, size, bold), || crate::os::form::run_handler(HWND(h), "paint"));
        // the control gone by its own method: nothing to keep it for
        if crate::os::form::ctl_of(HWND(h)).is_some_and(|c| c.1 == id) {
            crate::os::form::with_live(|l| l.painted.insert(id, phai_surface::painted::Painted::new(drawing)));
        }
        ran = true;
    }
    crate::os::form::set_at(win);
    ran
}

/// What a Paint method drew, in order.
pub(crate) struct Drawing(Vec<Order>);

impl phai_surface::painted::Paints for Drawing {
    fn draw(&self, p: &mut dyn Painter, r: Rect) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        p.clip(Some(r));
        let at = |b: Rect| Rect::new(r.x.saturating_add(b.x), r.y.saturating_add(b.y), b.w, b.h);
        for o in &self.0 {
            match o {
                Order::Fill(b, c) => {
                    let b = meet(at(*b), r);
                    if b.w > 0 && b.h > 0 {
                        p.fill(b, *c);
                    }
                }
                Order::Line(x1, y1, x2, y2, c) => {
                    if x1 == x2 || y1 == y2 {
                        // straight: one pixel sharp, its last point left out as Windows leaves it
                        let b = Rect::new(*x1.min(x2), *y1.min(y2), x1.abs_diff(*x2).max(1) as i32, y1.abs_diff(*y2).max(1) as i32);
                        let b = meet(at(b), r);
                        if b.w > 0 && b.h > 0 {
                            p.fill(b, *c);
                        }
                    } else {
                        let f = |v: i32, o: i32| (v as f32) + o as f32 + 0.5;
                        p.line(f(*x1, r.x), f(*y1, r.y), f(*x2, r.x), f(*y2, r.y), 1.0, *c);
                    }
                }
                Order::Text { text, x, y, size, bold, color } => {
                    let (line, base) = line_of(*size);
                    for (i, l) in text.split('\n').enumerate() {
                        let top = r.y + y + i as i32 * line;
                        if top > r.bottom() {
                            break;
                        }
                        p.text(l, *size, r.x + x, top + base, *color, *bold);
                    }
                }
                Order::Centred { text, size, bold, color } => {
                    let margin = (r.w / 10).min(40);
                    let (line, base) = line_of(*size);
                    let lines = phai_surface::edit::wrap(p, text, *size, (r.w - 2 * margin).max(1) as f32);
                    let mut y = r.y + ((r.h - lines.len() as i32 * line) / 2).max(0);
                    for (a, b) in lines {
                        let l = text[a..b].trim_end();
                        let w = p.width(l, *size, *bold);
                        p.text(l, *size, r.x + ((r.w as f32 - w) / 2.0).round() as i32, y + base, *color, *bold);
                        y += line;
                    }
                }
                Order::Icon(name, b, c) => p.icon_sized(name, at(*b), *c),
                Order::Pixels(pic) => {
                    let place = at(pic.place);
                    let seen = meet(place, r);
                    if seen.w > 0 && seen.h > 0 {
                        let m = pic.made_for(place, seen, p.scale());
                        p.image(&m.rgba, m.w, m.h, seen);
                    }
                }
            }
        }
        p.clip(None);
    }
}

/// Where `a` and `b` meet (no size: they do not), its sums never past what an i32 holds.
fn meet(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let right = a.x.saturating_add(a.w).min(b.x.saturating_add(b.w));
    let bottom = a.y.saturating_add(a.h).min(b.y.saturating_add(b.h));
    Rect::new(x, y, right.saturating_sub(x).max(0), bottom.saturating_sub(y).max(0))
}

impl Pixels {
    /// The part `seen` of the picture laid over `place`, at the screen's own pixels (`k` of them a unit): made
    /// once for each place and scale, kept for the next time the window is drawn.
    fn made_for(&self, place: Rect, seen: Rect, k: f32) -> Arc<Made> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, s, m)) = made.as_ref() {
            if *r == seen && *s == k {
                return m.clone();
            }
        }
        let m = Arc::new(self.make(place, seen, k));
        *made = Some((seen, k, m.clone()));
        m
    }

    fn make(&self, place: Rect, seen: Rect, k: f32) -> Made {
        let k = if k > 0.0 { k as f64 } else { 1.0 };
        let (w, h) = (((seen.w as f64 * k).round() as usize).max(1), ((seen.h as f64 * k).round() as usize).max(1));
        let across = spans(self.w, place.w as f64, (seen.x - place.x) as f64, seen.w as f64, w);
        let down = spans(self.h, place.h as f64, (seen.y - place.y) as f64, seen.h as f64, h);
        let at = |x: usize, y: usize| -> &[u8] {
            let i = (y * self.w + x) * 4;
            &self.bgra[i..i + 4]
        };
        let mut rgba = vec![255u8; w * h * 4];
        // pixel for pixel, or grown: each pixel as it is
        if across.iter().chain(&down).all(|s| s.len == 1) {
            for (j, row) in rgba.chunks_exact_mut(w * 4).enumerate() {
                let src = &self.bgra[down[j].from * self.w * 4..][..self.w * 4];
                for (s, o) in across.iter().zip(row.chunks_exact_mut(4)) {
                    let p = &src[s.from * 4..s.from * 4 + 4];
                    (o[0], o[1], o[2]) = (p[2], p[1], p[0]);
                    if self.alpha {
                        o[3] = p[3];
                    }
                }
            }
            return Made { rgba, w, h };
        }
        // shrunk: each pixel the mean of those it covers, counted by how much of each it covers - across first,
        // each row of the picture once, then down. Transparency: colours weighed by how solid they are
        let mut line: Vec<f32> = vec![0.0; w * 4];
        let mut sum: Vec<f32> = vec![0.0; w * 4];
        let mut last = usize::MAX;
        for (j, row) in rgba.chunks_exact_mut(w * 4).enumerate() {
            sum.iter_mut().for_each(|v| *v = 0.0);
            for n in 0..down[j].len {
                let y = down[j].from + n;
                if y != last {
                    for (s, o) in across.iter().zip(line.chunks_exact_mut(4)) {
                        let mut t = [0.0f32; 4];
                        for m in 0..s.len {
                            let p = at(s.from + m, y);
                            let a = if self.alpha { p[3] as f32 / 255.0 } else { 1.0 };
                            let wt = s.weight(m) * a;
                            t[0] += p[2] as f32 * wt;
                            t[1] += p[1] as f32 * wt;
                            t[2] += p[0] as f32 * wt;
                            t[3] += wt;
                        }
                        o.copy_from_slice(&t);
                    }
                    last = y;
                }
                let wt = down[j].weight(n);
                for (s, l) in sum.iter_mut().zip(&line) {
                    *s += l * wt;
                }
            }
            for (o, s) in row.chunks_exact_mut(4).zip(sum.chunks_exact(4)) {
                let a = s[3];
                if a > 0.0 {
                    for c in 0..3 {
                        o[c] = (s[c] / a + 0.5) as u8;
                    }
                }
                if self.alpha {
                    o[3] = (a * 255.0 + 0.5).min(255.0) as u8;
                }
            }
        }
        Made { rgba, w, h }
    }
}

/// The pixels of a picture one pixel of the screen covers, along one side: the first, how many, and how much of
/// the first and the last (the ones between, whole), their sum 1.
struct Span {
    from: usize,
    len: usize,
    first: f32,
    last: f32,
    mid: f32,
}

impl Span {
    fn weight(&self, n: usize) -> f32 {
        if n == 0 {
            self.first
        } else if n + 1 == self.len {
            self.last
        } else {
            self.mid
        }
    }
}

/// For each of `n` pixels of the screen over `shown` units starting `skip` into a place `over` units long: the
/// pixels it covers of a picture `size` long laid over that place.
fn spans(size: usize, over: f64, skip: f64, shown: f64, n: usize) -> Vec<Span> {
    let per = size as f64 / over;
    let step = shown / n as f64 * per;
    (0..n)
        .map(|i| {
            let a = (skip * per + i as f64 * step).clamp(0.0, size as f64);
            if step <= 1.000_001 {
                // as large as it is, or grown: the pixel under its middle
                let from = ((a + step / 2.0) as usize).min(size - 1);
                return Span { from, len: 1, first: 1.0, last: 1.0, mid: 1.0 };
            }
            let b = (a + step).min(size as f64);
            let from = (a as usize).min(size - 1);
            let to = (b.ceil() as usize).clamp(from + 1, size);
            let len = to - from;
            let total = (b - a).max(1e-9);
            if len == 1 {
                return Span { from, len, first: 1.0, last: 1.0, mid: 1.0 };
            }
            let first = (from as f64 + 1.0 - a) / total;
            let last = (b - (to as f64 - 1.0)) / total;
            Span { from, len, first: first as f32, last: last as f32, mid: (1.0 / total) as f32 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: usize, h: usize, alpha: bool, f: impl Fn(usize, usize) -> [u8; 4]) -> Pixels {
        let bgra = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| f(x, y)).collect();
        Pixels { bgra, w, h, place: Rect::new(0, 0, 1, 1), alpha, made: Mutex::new(None) }
    }

    #[test]
    fn a_picture_at_its_size_is_its_pixels() {
        let p = pic(7, 5, false, |x, y| [x as u8, y as u8, 200, 0]);
        let r = Rect::new(3, 4, 7, 5);
        let m = p.make(r, r, 1.0);
        assert_eq!((m.w, m.h), (7, 5));
        assert_eq!(&m.rgba[(2 * 7 + 6) * 4..][..4], [200, 2, 6, 255], "red first, and solid whatever its fourth byte");
        // the same picture over half its units on a screen at 200 %: still its own pixels
        let half = pic(8, 4, false, |x, y| [x as u8, y as u8, 9, 0]).make(Rect::new(0, 0, 4, 2), Rect::new(0, 0, 4, 2), 2.0);
        assert_eq!((half.w, half.h, &half.rgba[(3 * 8 + 5) * 4..][..4]), (8, 4, &[9u8, 3, 5, 255][..]));
    }

    #[test]
    fn shrunk_it_is_the_mean_and_an_even_colour_stays_even() {
        let p = pic(1919, 37, false, |_, _| [10, 120, 250, 0]);
        let r = Rect::new(0, 0, 777, 13);
        let m = p.make(r, r, 1.0);
        assert!(m.rgba.chunks_exact(4).all(|c| c == [250, 120, 10, 255]), "one colour stays that colour at every size");
        let p = pic(4, 2, false, |x, _| if x % 2 == 0 { [0; 4] } else { [200; 4] });
        let r = Rect::new(0, 0, 2, 1);
        assert_eq!(p.make(r, r, 1.0).rgba, [100, 100, 100, 255, 100, 100, 100, 255]);
    }

    #[test]
    fn zoomed_in_only_what_is_seen_is_made() {
        let p = pic(10, 10, false, |x, y| [x as u8, y as u8, 0, 0]);
        // laid over a million units: the control shows 50 x 40 of them
        let place = Rect::new(-500_000, -500_000, 1_000_000, 1_000_000);
        let m = p.make(place, Rect::new(0, 0, 50, 40), 1.0);
        assert_eq!((m.w, m.h), (50, 40));
        assert_eq!(&m.rgba[..4], [0, 5, 5, 255]);
        // at the edges of what numbers hold: nothing overflows
        let far = meet(Rect::new(i32::MAX - 2, i32::MIN, i32::MAX, i32::MAX), Rect::new(0, 0, 100, 100));
        assert!(far.w == 0 || far.h == 0);
    }

    #[test]
    fn transparency_does_not_bleed_black() {
        // a white pixel beside an empty one: half as solid, still white
        let p = pic(2, 1, true, |x, _| if x == 0 { [255; 4] } else { [0; 4] });
        let r = Rect::new(0, 0, 1, 1);
        assert_eq!(p.make(r, r, 1.0).rgba, [255, 255, 255, 128]);
    }

    #[test]
    fn a_picture_shorter_than_it_says_is_not_drawn() {
        let e = PaintEventArgs::new(100, 100, 0, false);
        e.draw_pixels(&[0; 15], (2, 2), (0, 0, 10, 10));
        e.draw_pixels(&[0; 16], (-2, 2), (0, 0, 10, 10));
        e.draw_pixels(&[0; 16], (i32::MAX, i32::MAX), (0, 0, 10, 10));
        e.draw_pixels(&[0; 16], (2, 2), (0, 0, 0, 10));
        assert!(e.orders.borrow().is_empty());
        e.draw_pixels(&[0; 16], (2, 2), (0, 0, 10, 10));
        assert_eq!(e.orders.borrow().len(), 1);
        e.clear("#000000");
        assert_eq!(e.orders.borrow().len(), 1, "what is under a clear is let go");
    }
}
