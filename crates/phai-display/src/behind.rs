//! What is really behind the glass (desktop/docs/look2.md, "หน้าต่างซ้อนหน้าต่าง"): where a glass
//! window, menu or card lies over another window, its frost is made from what is on the screen under
//! it, not from the wallpaper alone.
//!
//! The wallpaper's own frost ([`crate::wallpaper`], made once) stays the ground of it all: where no
//! window is behind, the pixels are exactly that frost, and nothing here is worked. Where one is, the
//! screen under the glass is taken at a quarter of its size, blurred, and only its difference from the
//! wallpaper (at the same size, the same blur) is laid on the frost. So the glass has no seam where a
//! window under it ends, and the bamboo keeps its grain where bamboo is seen.
//!
//! The quarter-size picture is kept from one redraw to the next: a redraw of a part of the screen
//! renews only that part of it, and what did not change there is not blurred again. [`Behind::reach`] widens the part so that it holds all the glass the
//! blur carries a change to.

use crate::canvas::{blur_on, Canvas, Rect};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// Physical pixels to a cell's side.
const CELL: i32 = 4;
/// The blur's radius in cells ([`blur_on`] passes three times, so a cell reaches `3 * RADIUS`).
const RADIUS: usize = 4;
/// Cells around the glass that its blur (and the smooth enlarging, one more) sees.
const MARGIN: i32 = 3 * RADIUS as i32 + 2;

/// A piece of glass with windows under it: drawn before window `at` of the scene (the count of the
/// windows: the cards and menus over them all).
#[derive(Debug, Clone, PartialEq)]
pub struct Need {
    pub at: usize,
    /// Which glass of those at `at`.
    pub kind: u8,
    /// Its place on the screen, logical.
    pub area: Rect,
    /// What lies under it, by place: another place, another picture.
    pub under: u64,
}

impl Need {
    /// `area` with the windows under it at `below` (their outlines): None when none of them, with its
    /// shadow, comes near enough for the glass to show it.
    pub fn new(at: usize, kind: u8, area: Rect, below: &[Rect], screen: Rect, scale: f32) -> Option<Need> {
        let area = area.intersect(&screen);
        let near = area.grow(logical_margin(scale) + 32);
        if area.is_empty() || !below.iter().any(|b| !b.intersect(&near).is_empty()) {
            return None;
        }
        let mut under = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |v: i32| under = (under ^ v as u32 as u64).wrapping_mul(0x100_0000_01b3);
        for r in std::iter::once(&screen).chain(below) {
            [r.x, r.y, r.w, r.h].into_iter().for_each(&mut eat);
        }
        eat(scale.to_bits() as i32);
        // a look changed over the same wallpaper: dark glass and light quiet what is behind each its own way
        eat(light_glass() as i32);
        Some(Need { at, kind, area, under })
    }
}

/// [`MARGIN`] in logical units, whole cells of it inside whatever the scale rounds.
pub(crate) fn logical_margin(scale: f32) -> i32 {
    ((MARGIN + 1) as f32 * CELL as f32 / scale.max(0.1)).ceil() as i32 + 1
}

struct Layer {
    need: Need,
    /// The cells kept (in cells of the screen).
    region: Rect,
    cells: Vec<u32>,
    /// What the glass shows of them (their blur's difference from the wallpaper's, and how much of the
    /// cell is not wallpaper, 0..256): the same cells, shared with the painters.
    diff: Arc<Vec<[i32; 4]>>,
}

/// The wallpaper in cells, and those blurred.
struct Wall {
    of: Weak<Vec<u32>>,
    size: (usize, usize),
    cells: Vec<u32>,
    soft: Vec<u32>,
}

#[derive(Default)]
pub struct Behind {
    wall: Option<Wall>,
    layers: Vec<Layer>,
    /// What the glass took of the last redraw (this thread's part of it); zero when there was none.
    pub took: Duration,
    pace: Pace,
}

/// Whether this machine keeps up with the glass: an old one, or one busy with other work, is given the
/// wallpaper's frost alone, which costs nothing, rather than windows that drag behind the pointer.
#[derive(Default)]
struct Pace {
    /// The last redraws' costs, ms, the glass's and the whole redraw's: the oldest written over.
    costs: [(f32, f32); Pace::OVER],
    seen: usize,
    /// Resting since, and for how long (longer each time it could not keep up).
    rest: Option<(Instant, Duration)>,
    next: Duration,
}

impl Pace {
    /// Redraws judged together: one slow frame says nothing.
    const OVER: usize = 12;
    /// More than this for each, on the average, is too slow (a frame at 60 Hz is 16.7 ms, and the rest
    /// of the picture is to be drawn too).
    const MOST: f32 = 20.0;
    /// And only where it is at least this much of the whole redraw: where all the drawing is slow, a rest
    /// would take the look away and give next to no speed for it (seen in QEMU, 2026-12-22: 10-17 %).
    const SHARE: f32 = 0.5;
    const FIRST: Duration = Duration::from_secs(60);
    const LONGEST: Duration = Duration::from_secs(3600);

    /// The glass's part `took` of a redraw of `whole`; when the glass goes to rest by it, the mean of both, ms.
    fn note(&mut self, took: Duration, whole: Duration, now: Instant) -> Option<(f32, f32)> {
        if self.rest.is_some() || took.is_zero() {
            return None;
        }
        self.costs[self.seen % Self::OVER] = (took.as_secs_f32() * 1000.0, whole.as_secs_f32() * 1000.0);
        self.seen += 1;
        let mean = |f: fn(&(f32, f32)) -> f32| self.costs.iter().map(f).sum::<f32>() / Self::OVER as f32;
        let (glass, all) = (mean(|c| c.0), mean(|c| c.1));
        if self.seen < Self::OVER || glass <= Self::MOST || glass < all * Self::SHARE {
            return None;
        }
        let long = if self.next.is_zero() { Self::FIRST } else { self.next };
        self.next = (long * 4).min(Self::LONGEST);
        self.rest = Some((now, long));
        self.seen = 0;
        Some((glass, all))
    }

    /// Up again after its rest, only at a moment when no glass lies over a window (`none`): the look
    /// never turns under the person's eyes.
    fn wake(&mut self, none: bool, now: Instant) {
        if none && self.rest.is_some_and(|(at, long)| now.duration_since(at) >= long) {
            self.rest = None;
        }
    }
}

/// The mean of cell (`x`, `y`) of a `w` x `h` picture.
#[inline]
fn cell(px: &[u32], w: usize, h: usize, x: usize, y: usize) -> u32 {
    let k = CELL as usize;
    let (x0, x1) = (x * k, (x * k + k).min(w));
    let (y0, y1) = (y * k, (y * k + k).min(h));
    // red and blue together, green alone: 16 pixels of 8 bits fit
    let (mut rb, mut g) = (0u32, 0u32);
    for row in px.chunks_exact(w).take(y1).skip(y0) {
        for p in &row[x0..x1] {
            rb += p & 0x00FF_00FF;
            g += (p >> 8) & 0xFF;
        }
    }
    let n = ((x1 - x0) * (y1 - y0)).max(1) as u32;
    if n == 16 {
        return 0xFF00_0000 | ((rb >> 4) & 0x00FF_00FF) | (g >> 4) << 8;
    }
    0xFF00_0000 | ((rb >> 16) / n) << 16 | (g / n) << 8 | (rb & 0xFFFF) / n
}

/// The cells of `region` that `phys` (pixels, on a `w` x `h` screen) holds whole.
fn whole_cells(phys: Rect, region: Rect, w: i32, h: i32) -> Rect {
    let up = |v: i32| v.div_euclid(CELL) + (v.rem_euclid(CELL) != 0) as i32;
    let end = |v: i32, size: i32| if v >= size { up(size) } else { v.div_euclid(CELL) };
    let (x0, y0) = (up(phys.x), up(phys.y));
    Rect::new(x0, y0, (end(phys.right(), w) - x0).max(0), (end(phys.bottom(), h) - y0).max(0)).intersect(&region)
}

/// The cells that touch `phys`, `more` around them, on the screen.
fn touching(phys: Rect, more: i32, w: i32, h: i32) -> Rect {
    let up = |v: i32| (v + CELL - 1).div_euclid(CELL);
    let (x0, y0) = (phys.x.div_euclid(CELL), phys.y.div_euclid(CELL));
    Rect::new(x0, y0, up(phys.right()) - x0, up(phys.bottom()) - y0).grow(more).intersect(&Rect::new(0, 0, up(w), up(h)))
}

/// What is behind kept quiet enough for the words on the glass, whatever is there (a white page under
/// dark glass, a black one under light): its brightness past a quarter of the way is pressed to a
/// quarter of itself, its colour kept.
fn quiet(c: [i32; 3], light: bool) -> [i32; 3] {
    let c = if light { c.map(|v| 255 - v) } else { c };
    let y = (c[0] * 54 + c[1] * 183 + c[2] * 19) >> 8;
    let out = if y > 64 { c.map(|v| v * (64 + (y - 64) / 4) / y) } else { c };
    if light { out.map(|v| 255 - v) } else { out }
}

/// Is the glass a light one (dark words on it)?
fn light_glass() -> bool {
    phai_surface::look::palette().is_some_and(|p| (p.glass.r as u32 * 54 + p.glass.g as u32 * 183 + p.glass.b as u32 * 19) >> 8 > 128)
}

/// What glass shows of a blurred cell `s` where the wallpaper's is `b`: the difference, kept quiet, and
/// how much of the cell is not wallpaper (0..256).
fn apart(s: u32, b: u32, light: bool) -> [i32; 4] {
    if s == b {
        return [0; 4];
    }
    let rgb = |p: u32| [(p >> 16 & 0xFF) as i32, (p >> 8 & 0xFF) as i32, (p & 0xFF) as i32];
    let (s, b) = (rgb(s), rgb(b));
    let d = (0..3).map(|k| (s[k] - b[k]).abs()).max().unwrap_or(0);
    let cov = (d * 256 / 24).min(256);
    let q = quiet(s, light);
    let mix = |k: usize| s[k] + (q[k] - s[k]) * cov / 256 - b[k];
    [mix(0), mix(1), mix(2), cov]
}

impl Behind {
    /// The glass to work for of those over windows: none of them while this machine cannot keep up.
    pub fn wanted(&self, needs: Vec<Need>) -> Vec<Need> {
        if self.pace.rest.is_some() { vec![] } else { needs }
    }

    /// Before a redraw: whether any glass lies over a window (`none`: not one).
    pub fn wake(&mut self, none: bool, now: Instant) {
        self.pace.wake(none, now);
    }

    /// After a redraw that took `whole`: when the glass has just gone to rest (the screen is to be drawn
    /// again), what it took and what the whole took, ms on the average.
    pub fn judge(&mut self, whole: Duration, now: Instant) -> Option<(f32, f32)> {
        let took = std::mem::take(&mut self.took);
        // PHAI_GLASS=always: never at rest (to measure what the glass costs)
        static ALWAYS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *ALWAYS.get_or_init(|| std::env::var("PHAI_GLASS").is_ok_and(|v| v == "always")) {
            return None;
        }
        self.pace.note(took, whole, now)
    }

    fn kept(&self, n: &Need) -> bool {
        self.layers.iter().any(|l| l.need == *n)
    }

    /// `clip` (logical) widened to all that must be drawn again with it: the glass a change under it
    /// spreads to, and the whole of what is under glass that was not there at the last redraw.
    pub fn reach(&self, needs: &[Need], clip: Rect, screen: Rect, scale: f32) -> Rect {
        if needs.is_empty() || clip.is_empty() {
            return clip;
        }
        let m = logical_margin(scale);
        // whole cells of every pixel that changed
        let mut clip = clip.grow((CELL as f32 / scale.max(0.1)).ceil() as i32 + 1);
        for n in needs {
            let region = n.area.grow(m);
            if !self.kept(n) {
                clip = clip.union(&region);
            } else if !clip.intersect(&region).is_empty() {
                clip = clip.union(&clip.grow(m).intersect(&n.area.grow(2)));
            }
        }
        clip.intersect(&screen)
    }

    /// Forgets the glass that is gone.
    pub fn keep(&mut self, needs: &[Need]) {
        self.layers.retain(|l| needs.contains(&l.need));
        if needs.is_empty() {
            // nothing over a window: no memory held for it
            self.wall = None;
        }
    }

    /// What is behind the glass of `needs`, for each painter to make its band's frost from
    /// ([`frost`]): `c` holds, within `clip`, the screen as it is under them.
    pub fn panes(&mut self, needs: &[Need], wallpaper: &Arc<Vec<u32>>, c: &Canvas, clip: Rect) -> Vec<Pane> {
        let (w, h) = (c.w, c.h);
        if w == 0 || h == 0 || wallpaper.len() != w * h || c.px.len() != w * h {
            return vec![];
        }
        let (cw, ch) = (w.div_ceil(CELL as usize), h.div_ceil(CELL as usize));
        let same = self.wall.as_ref().is_some_and(|k| k.size == (w, h) && k.of.upgrade().is_some_and(|a| Arc::ptr_eq(&a, wallpaper)));
        if !same {
            let mut cells = Vec::with_capacity(cw * ch);
            for y in 0..ch {
                cells.extend((0..cw).map(|x| cell(wallpaper, w, h, x, y)));
            }
            let soft = blur_on(&cells, cw, ch, RADIUS, 1);
            self.wall = Some(Wall { of: Arc::downgrade(wallpaper), size: (w, h), cells, soft });
            self.layers.clear();
        }
        let Some(wall) = &self.wall else { return vec![] };
        let light = light_glass();
        let pc = c.phys(clip).intersect(&c.full());
        let mut out = Vec::with_capacity(needs.len());
        for n in needs {
            let at = match self.layers.iter().position(|l| l.need == *n) {
                Some(i) => i,
                None => {
                    self.layers.retain(|l| (l.need.at, l.need.kind) != (n.at, n.kind));
                    let region = touching(c.phys(n.area), MARGIN, w as i32, h as i32);
                    let mut cells = Vec::with_capacity((region.w * region.h).max(0) as usize);
                    for y in region.y..region.bottom() {
                        let a = y as usize * cw + region.x as usize;
                        cells.extend_from_slice(&wall.cells[a..a + region.w as usize]);
                    }
                    // as the wallpaper: no difference
                    let diff = Arc::new(vec![[0; 4]; cells.len()]);
                    self.layers.push(Layer { need: n.clone(), region, cells, diff });
                    self.layers.len() - 1
                }
            };
            let l = &mut self.layers[at];
            let (r, rw) = (l.region, l.region.w as usize);
            let fresh = whole_cells(pc, r, w as i32, h as i32);
            // the cells that changed, the least rectangle of them
            let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
            for y in fresh.y..fresh.bottom() {
                let row = (y - r.y) as usize * rw;
                for x in fresh.x..fresh.right() {
                    let (is, was) = (cell(&c.px, w, h, x as usize, y as usize), &mut l.cells[row + (x - r.x) as usize]);
                    if is != *was {
                        *was = is;
                        (x0, x1) = (x0.min(x), x1.max(x + 1));
                        (y0, y1) = (y0.min(y), y1.max(y + 1));
                    }
                }
            }
            if x0 < x1 {
                // as far as the blur carries the change, and the cells that blur sees
                let reach = 3 * RADIUS as i32;
                let turned = Rect::new(x0, y0, x1 - x0, y1 - y0).grow(reach).intersect(&r);
                let part = turned.grow(reach).intersect(&r);
                let (pw, ph) = (part.w as usize, part.h as usize);
                let mut cells = Vec::with_capacity(pw * ph);
                for y in part.y..part.bottom() {
                    let a = (y - r.y) as usize * rw + (part.x - r.x) as usize;
                    cells.extend_from_slice(&l.cells[a..a + pw]);
                }
                // on this thread: so few cells are blurred sooner than threads are started
                let soft = blur_on(&cells, pw, ph, RADIUS, 1);
                let diff = Arc::make_mut(&mut l.diff);
                for y in turned.y..turned.bottom() {
                    for x in turned.x..turned.right() {
                        let s = soft[(y - part.y) as usize * pw + (x - part.x) as usize];
                        diff[(y - r.y) as usize * rw + (x - r.x) as usize] = apart(s, wall.soft[y as usize * cw + x as usize], light);
                    }
                }
            }
            let show = c.phys(n.area).intersect(&pc);
            if !show.is_empty() {
                out.push(Pane { diff: l.diff.clone(), part: r, show });
            }
        }
        out
    }
}

/// What is behind one piece of glass: its difference from the wallpaper, in cells.
pub struct Pane {
    diff: Arc<Vec<[i32; 4]>>,
    /// The cells `diff` holds.
    part: Rect,
    /// The pixels it is for.
    show: Rect,
}

/// The wallpaper's frost with `panes` on it, a picture of the screen's size right within the panes and
/// `c`'s clip (a painter's band, so the painters share the work); None when no pane is in the clip.
///
/// `sheet` is the picture of the step before, written over when nothing holds it any more: a redraw's
/// steps share one, for a screen's worth of new memory costs more than the drawing on it.
pub fn frost(panes: &[Pane], wall: &[u32], frosted: &[u32], c: &Canvas, sheet: &mut Option<Arc<Vec<u32>>>) -> Option<Arc<Vec<u32>>> {
    let (w, size) = (c.w, c.w * c.h);
    let pc = c.phys(c.clip).intersect(&c.full());
    if wall.len() != size || frosted.len() != size || panes.iter().all(|p| p.show.intersect(&pc).is_empty()) {
        return None;
    }
    // zeroed pages cost nothing until written: only the glass's own rows are
    let mut held = sheet.take().filter(|s| s.len() == size && Arc::strong_count(s) == 1).unwrap_or_else(|| Arc::new(vec![0u32; size]));
    let out = Arc::make_mut(&mut held);
    for p in panes {
        let show = p.show.intersect(&pc);
        for y in show.y..show.bottom() {
            enlarge_row(p, y, show, wall, frosted, w, &mut out[y as usize * w..(y as usize + 1) * w]);
        }
    }
    *sheet = Some(held.clone());
    Some(held)
}

/// Row `y` of the pane `p`, its cells enlarged smoothly over the pixels of `show`, on the frost.
fn enlarge_row(p: &Pane, y: i32, show: Rect, wall: &[u32], frosted: &[u32], w: usize, line: &mut [u32]) {
    const T: i32 = 2 * CELL;
    // the parts of a cell's side, twice over: divided by shifting
    const SHIFT: u32 = (T * T).trailing_zeros();
    let (pw, ph) = (p.part.w, p.part.h);
    // a pixel's middle in eighths of a cell from the first cell's middle
    let ey = 2 * (y - p.part.y * CELL) + 1 - CELL;
    let (y0, ty) = (ey.div_euclid(T), ey.rem_euclid(T));
    let row = |y: i32| &p.diff[(y.clamp(0, ph - 1) * pw) as usize..][..pw as usize];
    let (above, below) = (row(y0), row(y0 + 1));
    let down = |x: i32| -> [i32; 4] {
        let x = x.clamp(0, pw - 1) as usize;
        std::array::from_fn(|k| above[x][k] * (T - ty) + below[x][k] * ty)
    };
    let at = y as usize * w;
    let (wall, frosted) = (&wall[at..at + w], &frosted[at..at + w]);
    let ex = 2 * (show.x - p.part.x * CELL) + 1 - CELL;
    let (mut cx, mut tx) = (ex.div_euclid(T), ex.rem_euclid(T));
    let mut left = down(cx);
    let mut x = show.x as usize;
    let end = show.right().max(show.x) as usize;
    while x < end {
        // the pixels between the same two cells' middles, together
        let right = down(cx + 1);
        let to = (x + ((T - tx + 1) / 2) as usize).min(end);
        if left[3] | right[3] == 0 {
            line[x..to].copy_from_slice(&frosted[x..to]);
        } else {
            let mut v: [i32; 4] = std::array::from_fn(|k| left[k] * (T - tx) + right[k] * tx);
            let step: [i32; 4] = std::array::from_fn(|k| 2 * (right[k] - left[k]));
            for ((o, &f), &g) in line[x..to].iter_mut().zip(&frosted[x..to]).zip(&wall[x..to]) {
                // the sharp bamboo in the frost (40 of 256 of it) goes where a window covers it
                let cov = ((v[3] >> SHIFT) * 47) >> 8;
                let ch = |k: usize, sh: u32| {
                    let (f, g) = ((f >> sh & 0xFF) as i32, (g >> sh & 0xFF) as i32);
                    ((f + (v[k] >> SHIFT) - (((g - f) * cov) >> 8)).clamp(0, 255) as u32) << sh
                };
                *o = 0xFF00_0000 | ch(0, 16) | ch(1, 8) | ch(2, 0);
                for k in 0..4 {
                    v[k] += step[k];
                }
            }
        }
        tx = tx + 2 * (to - x) as i32 - T;
        x = to;
        cx += 1;
        left = right;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{draw, draw_bands, glass_over, Scene, WinView};

    fn win<'a>(title: &'a str, rect: Rect, px: Option<&'a [u32]>) -> WinView<'a> {
        let whole = Rect::new(0, 0, rect.w, rect.h);
        WinView { title, rect, pic: px.map(|p| (p, rect.w as usize, whole, whole)), clear: false, active: px.is_none(), lines: &[], setup: None, framed: true, showcase: false, machine: None, control: None, sudo: None, server: None, extras: vec![] }
    }

    fn scene<'a>(windows: Vec<WinView<'a>>) -> Scene<'a> {
        Scene {
            cursor: None, windows, tasks: vec![], dock_held: None, app: "", live: false, icon_px: 48, springs: None, programs: None, ctx: None, person: "", thai: false, caps: false,
            when: crate::shell::when(0), pointer: (0, 0), hover: None, toast: None, notice: None, update: None, power_ask: None, secure: None, ghosts: vec![], volume: None, battery: None,
            drives: 0, login: None, quick: None, bell: None, unread: false, switcher: None, snap_target: None, phai_menu: None,
            // no menu bar or dock: how far the dock has hidden is one value for the program, and other tests move it
            full_screen: true,
        }
    }

    const W: usize = 640;
    const H: usize = 480;
    const LOW: Rect = Rect { x: 60, y: 90, w: 300, h: 200 };
    const TOP: Rect = Rect { x: 200, y: 160, w: 320, h: 220 };

    fn page(color: u32) -> Vec<u32> {
        vec![color; (LOW.w * LOW.h) as usize]
    }

    /// A look over a striped wallpaper (the grove itself takes seconds to draw in a debug build).
    fn striped(w: usize, h: usize, scale: f32) -> crate::shell::Look {
        let wall: Vec<u32> = (0..w * h).map(|i| 0xFF00_0000 | ((i % w / 9 % 5) as u32 * 0x04_1206 + (i / w / 40) as u32 * 0x01_0301)).collect();
        let soft = crate::bamboo::frost(&wall, w, h);
        crate::look_with(scale, wall, soft)
    }

    fn at(c: &Canvas, x: i32, y: i32) -> [i32; 3] {
        let p = c.px[y as usize * c.w + x as usize];
        [(p >> 16 & 0xFF) as i32, (p >> 8 & 0xFF) as i32, (p & 0xFF) as i32]
    }

    /// The window behind is seen through the glass in its own colour, quiet enough for the words; where
    /// no window is behind (past the blur), and with no window there at all, the pixels are the bamboo's
    /// frost exactly as before.
    #[test]
    fn a_window_behind_is_seen_through_the_glass() {
        let _one = crate::personalize::trying();
        let mut look = striped(W, H, 1.0);
        let mut shot = |windows: Vec<WinView>| {
            let mut c = Canvas::new(W, H);
            draw(&mut c, &mut look, &scene(windows));
            c
        };
        let (white, red) = (page(0xFFFF_FFFF), page(0xFFE0_2020));
        let bare = shot(vec![win("b", TOP, None)]);
        let on_white = shot(vec![win("a", LOW, Some(&white)), win("b", TOP, None)]);
        let on_red = shot(vec![win("a", LOW, Some(&red)), win("b", TOP, None)]);
        // well inside both windows
        let (w, r) = (at(&on_white, 270, 230), at(&on_red, 270, 230));
        assert!(w.iter().all(|v| (40..=90).contains(v)), "white behind shows, and stays under the words: {w:?}");
        assert!(r[0] > r[1] + 20 && r[0] > r[2] + 20, "red behind is seen red: {r:?}");
        // far from the lower window: the same pixels as with nothing behind
        for (x, y) in [(480, 200), (500, 350), (440, 360)] {
            assert_eq!(at(&on_white, x, y), at(&bare, x, y), "at {x},{y}");
        }
    }

    /// The lower window changes (a film, a caret) and only that part is drawn again, widened by
    /// `reach`: the screen is the one a whole redraw makes, pixel for pixel; with a window moved, one
    /// more on top, at 100 % and 150 %, on one core and on four.
    #[test]
    fn a_part_drawn_again_is_the_whole_drawn_again() {
        let _one = crate::personalize::trying();
        for scale in [1.0f32, 1.5] {
            let (pw, ph) = ((W as f32 * scale) as usize, (H as f32 * scale) as usize);
            let mut look = striped(pw, ph, scale);
            let mut fresh = striped(pw, ph, scale);
            fresh.wallpaper = look.wallpaper.clone();
            fresh.frosted = look.frosted.clone();
            let mut workers: Vec<_> = (0..3).map(|_| (look.worker(), Canvas::scaled(pw, ph, scale))).collect();
            let screen = Rect::new(0, 0, W as i32, H as i32);
            let mut kept = Canvas::scaled(pw, ph, scale);
            let third = Rect::new(120, 250, 260, 150);
            let mut px = page(0xFF30_60A0);
            draw(&mut kept, &mut look, &scene(vec![win("a", LOW, Some(&px)), win("b", TOP, None), win("c", third, None)]));
            let mut top = TOP;
            for step in if scale == 1.0 { 0..4 } else { 2..4 } {
                // a small patch of the lower window changes, near and under the glass
                let patch = Rect::new(LOW.x + 90 + step * 17, LOW.y + 40 + step * 11, 23, 9);
                for y in patch.y..patch.bottom() {
                    for x in patch.x..patch.right() {
                        px[((y - LOW.y) * LOW.w + x - LOW.x) as usize] = 0xFFFF_E040 ^ (step as u32 * 0x30_3030);
                    }
                }
                let mut damage = patch;
                if step == 3 {
                    let was = crate::shell::outline(top, true).grow(32);
                    top.x += 31;
                    damage = damage.union(&was).union(&crate::shell::outline(top, true).grow(32));
                }
                let s = scene(vec![win("a", LOW, Some(&px)), win("b", top, None), win("c", third, None)]);
                let clip = look.behind.reach(&glass_over(&s, screen, scale), damage, screen, scale);
                assert!(clip.w < screen.w || step == 3, "a small change stays a small redraw: {clip:?}");
                kept.clip = clip;
                if step % 2 == 0 {
                    draw(&mut kept, &mut look, &s);
                } else {
                    draw_bands(&mut kept, &mut look, &mut workers, &s);
                }
                let mut whole = Canvas::scaled(pw, ph, scale);
                fresh.behind = Behind::default();
                draw(&mut whole, &mut fresh, &s);
                let bad = kept.px.iter().zip(&whole.px).position(|(a, b)| a != b);
                assert_eq!(bad.map(|i| (i % pw, i / pw)), None, "scale {scale}, step {step}, clip {clip:?}");
            }
        }
    }

    /// A machine that cannot keep up goes back to the wallpaper's frost, once, and tries again later, only
    /// when no glass lies over a window; one slow frame, or many quick ones, change nothing.
    #[test]
    fn a_slow_machine_rests_the_glass() {
        let (ms, t0) = (Duration::from_millis, Instant::now());
        let mut p = Pace::default();
        for i in 0..200 {
            assert!(p.note(ms(if i % 12 == 0 { 150 } else { 4 }), ms(160), t0).is_none(), "a slow frame now and then");
        }
        // everything slow, the glass a small part of it: a rest would only take the look away
        let mut p = Pace::default();
        assert!((0..50).all(|_| p.note(ms(60), ms(400), t0).is_none()), "the glass is not what is slow");
        let mut p = Pace::default();
        assert_eq!((0..12).filter(|_| p.note(ms(60), ms(80), t0).is_some()).count(), 1, "slow twelve times over");
        assert!(p.note(ms(60), ms(80), t0).is_none(), "said once");
        p.wake(true, t0 + Duration::from_secs(30));
        assert!(p.rest.is_some(), "too soon");
        p.wake(false, t0 + Duration::from_secs(90));
        assert!(p.rest.is_some(), "not under the person's eyes");
        p.wake(true, t0 + Duration::from_secs(90));
        assert!(p.rest.is_none());
        for _ in 0..12 {
            p.note(ms(60), ms(80), t0);
        }
        assert_eq!(p.rest.map(|r| r.1), Some(Duration::from_secs(240)), "a longer rest the second time");
    }

    /// No glass over a window: nothing is worked, nothing is kept, the redraw is not widened.
    #[test]
    fn windows_side_by_side_cost_nothing() {
        let _one = crate::personalize::trying();
        let mut look = striped(W, H, 1.0);
        let white = page(0xFFFF_FFFF);
        let screen = Rect::new(0, 0, W as i32, H as i32);
        let over = scene(vec![win("a", LOW, Some(&white)), win("b", TOP, None)]);
        let mut c = Canvas::new(W, H);
        draw(&mut c, &mut look, &over);
        assert_eq!(look.behind.layers.len(), 1);
        let one = scene(vec![win("b", TOP, None)]);
        draw(&mut c, &mut look, &one);
        assert!(look.behind.layers.is_empty() && look.behind.wall.is_none());
        let small = Rect::new(300, 200, 10, 10);
        assert_eq!(look.behind.reach(&glass_over(&one, screen, 1.0), small, screen, 1.0), small);
    }

    /// Whatever is behind, the words on the glass stay readable: dark glass never brighter than the
    /// main words allow (4.5 to 1), nor light glass darker.
    #[test]
    fn what_is_behind_never_drowns_the_words() {
        for c in [[255, 255, 255], [255, 255, 0], [0, 255, 0], [255, 0, 0], [0, 0, 0], [90, 200, 250]] {
            let lum = |c: [i32; 3]| (c[0] * 54 + c[1] * 183 + c[2] * 19) >> 8;
            assert!(lum(quiet(c, false)) <= 112, "{c:?}");
            assert!(lum(quiet(c, true)) >= 255 - 113, "{c:?}");
        }
        assert_eq!(quiet([10, 40, 20], false), [10, 40, 20], "a dark window as it is");
    }
}
