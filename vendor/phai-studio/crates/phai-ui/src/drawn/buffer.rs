//! The window's buffer: each frame only what changed is drawn again and put on the screen, the
//! picture still the same, pixel for pixel, as drawing the whole window (phai-office's request,
//! 2026-12-08, the owner: "ทำ buffer ต่อเลย"; phai-studio docs/requests.md).
//!
//! How: the frame is first walked without drawing ([`Record`], a painter that lays no pixel): every
//! drawing order of the ground, the form (every control of every kind), the program's own drawing
//! (`Program::paint`, `paint_part`), the menus and dialogs over it and the window's own buttons is
//! hashed into the 32-pixel tiles it may touch, in order. A tile whose hash is the last frame's has
//! the same orders, the same way round, so the same pixels: it is left as it is. The tiles that
//! changed are joined into a few rectangles, and each is drawn again from the ground up with the
//! canvas held to it ([`Canvas::band`]), then only those are put on the screen.
//!
//! What it bears (the request's "ถ้า..."):
//! - springs, the caret, a program's drawing: whatever they change changes their orders, so their
//!   tiles, glow and shadow included (they are orders too); a program needs to tell nothing
//! - see-through ground: every rectangle is drawn from the ground up, never blended over the old
//! - menus, dialogs, tooltips: their orders come and go, so the tiles they covered are drawn again
//! - size, scale, theme, ground, the desktop's text size, the frosted wallpaper: the whole window
//! - controls over each other: a tile's hash is of every order touching it, in order
//! - water (a drop that bends what is below it): its rectangle is drawn whole with all it reads,
//!   and it is drawn again when anything under what it reads changed
//! - thousands of changes: at most [`MOST`] rectangles, the tiles bounded by the window's size;
//!   more than [`WHOLE`] of the window is drawn whole; nothing is kept but the last frame's tiles
//! - a picture the program draws from its own state: drawn twice a frame (walked, then drawn), so
//!   it must not change between the two but by its state (as a picture of the same state should)

use super::*;
use std::sync::Arc;

/// A tile's side in physical pixels (a power of two).
const TILE: i32 = 32;
const SHIFT: i32 = 5;
/// At most this many rectangles drawn again in a frame: more are joined into fewer.
pub const MOST: usize = 12;
/// More than this part of the window changed: drawn whole, in one go.
pub const WHOLE: f32 = 0.6;

/// What a frame drew again, in physical pixels: the whole window, or these rectangles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Damage {
    pub full: bool,
    pub rects: Vec<CRect>,
}

impl Damage {
    /// The whole canvas `c`.
    pub fn all(c: &Canvas) -> Damage {
        Damage { full: true, rects: vec![CRect::new(0, 0, c.w as i32, c.h as i32)] }
    }
    /// Nothing changed.
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }
    /// The pixels drawn again (rectangles that overlap are counted twice).
    pub fn pixels(&self) -> i64 {
        self.rects.iter().map(|r| r.w.max(0) as i64 * r.h.max(0) as i64).sum()
    }
}

/// A 64-bit hash, quick (not for secrets): each value mixed in turn, so order counts.
#[derive(Clone, Copy)]
struct H(u64);

const K: u64 = 0x9E37_79B9_7F4A_7C15;

impl H {
    fn u(self, v: u64) -> H {
        H((self.0 ^ v).wrapping_mul(K).rotate_left(29))
    }
    fn i(self, v: i32) -> H {
        self.u(v as u32 as u64)
    }
    fn f(self, v: f32) -> H {
        self.u(v.to_bits() as u64)
    }
    fn rgb(self, c: (u8, u8, u8)) -> H {
        self.u((c.0 as u64) << 16 | (c.1 as u64) << 8 | c.2 as u64)
    }
    fn rect(self, r: CRect) -> H {
        self.i(r.x).i(r.y).i(r.w).i(r.h)
    }
    /// Run on a whole page's picture every frame (18 MB for 2880 x 1600): four lanes of 8 bytes a
    /// step, which the processor works at side by side (Phai Browser's session measured 3-5 ms down
    /// to 1.3-2.4 ms); each word still changes its lane whatever its value, as one lane did.
    fn bytes(self, b: &[u8]) -> H {
        let mut h = self.u(b.len() as u64);
        let mut lanes = [0x243F_6A88_85A3_08D3u64, 0x1319_8A2E_0370_7344, 0xA409_3822_299F_31D0, 0x082E_FA98_EC4E_6C89];
        let mut chunks = b.chunks_exact(32);
        for c in &mut chunks {
            for (i, l) in lanes.iter_mut().enumerate() {
                let w = u64::from_le_bytes([c[i * 8], c[i * 8 + 1], c[i * 8 + 2], c[i * 8 + 3], c[i * 8 + 4], c[i * 8 + 5], c[i * 8 + 6], c[i * 8 + 7]]);
                *l = (*l ^ w).wrapping_mul(K);
            }
        }
        for l in lanes {
            h = h.u(l);
        }
        for &x in chunks.remainder() {
            h = h.u(x as u64);
        }
        h.u(0xB0F)
    }
    fn s(self, s: &str) -> H {
        self.bytes(s.as_bytes())
    }
}

/// The tiles of one frame: each the hash of the orders that may touch it, in order.
struct Tiles {
    cols: i32,
    rows: i32,
    v: Vec<u64>,
}

impl Tiles {
    fn new(w: usize, h: usize) -> Tiles {
        let (cols, rows) = ((w as i32 + TILE - 1) >> SHIFT, (h as i32 + TILE - 1) >> SHIFT);
        Tiles { cols, rows, v: vec![0; (cols * rows).max(0) as usize] }
    }
    /// The tiles `b` (physical, already inside the canvas) meets: (first col, first row, cols, rows).
    fn span(&self, b: CRect) -> Option<(i32, i32, i32, i32)> {
        if b.w <= 0 || b.h <= 0 {
            return None;
        }
        let (c0, r0) = ((b.x >> SHIFT).max(0), (b.y >> SHIFT).max(0));
        let (c1, r1) = (((b.right() - 1) >> SHIFT).min(self.cols - 1), ((b.bottom() - 1) >> SHIFT).min(self.rows - 1));
        (c1 >= c0 && r1 >= r0).then_some((c0, r0, c1 - c0 + 1, r1 - r0 + 1))
    }
    /// An order touching `b` with hash `h`.
    fn mark(&mut self, b: CRect, h: H) {
        let Some((c0, r0, nc, nr)) = self.span(b) else { return };
        let h = h.rect(b).0;
        for r in r0..r0 + nr {
            for c in c0..c0 + nc {
                let t = &mut self.v[(r * self.cols + c) as usize];
                *t = (t.rotate_left(7) ^ h).wrapping_mul(K);
            }
        }
    }
}

fn cr(r: Rect) -> CRect {
    CRect::new(r.x, r.y, r.w, r.h)
}

/// A drop of water's place: where it draws and what it reads (physical).
#[derive(Clone, Copy)]
struct Reader {
    draws: CRect,
    reads: CRect,
}

/// The painter that walks a frame: each order hashed into its tiles, no pixel laid; sizes of words
/// asked of the real painter, so the frame is laid out as it will be drawn. Its clip is the
/// canvas's own (the painter's clip is kept as drawing keeps it).
struct Record<'a, 'b> {
    s: Surface<'a>,
    t: &'b mut Tiles,
    readers: &'b mut Vec<Reader>,
    /// Orders walked (for the numbers).
    orders: usize,
}

impl Record<'_, '_> {
    fn mark(&mut self, b: CRect, h: H) {
        self.orders += 1;
        self.t.mark(b, h);
    }
    /// Words' room: from an em left of `x` to an em past their width, two ems above the baseline
    /// (Thai's marks over tall letters) to one below. `w` and `em` as the look measures them: the
    /// glyphs are drawn `look.scale` pixels a unit from the canvas's physical point of (x, baseline).
    fn words(&mut self, x: i32, baseline: i32, w: f32, em: f32, h: H) {
        let k = self.s.look.scale.max(0.01);
        let em = (em * k).max(1.0).ceil() as i32 + 1;
        let (px, py) = self.s.c.phys_at(x, baseline);
        let r = CRect::new(px - em, py - 2 * em, (w * k).ceil() as i32 + 2 * em, 3 * em);
        let b = self.s.c.visible_px(r);
        self.mark(b, h);
    }
}

impl Painter for Record<'_, '_> {
    fn fill(&mut self, r: Rect, color: u32) {
        // a colour of nothing lays nothing (Canvas::fill)
        if color != 0 {
            let b = self.s.c.visible(cr(r));
            self.mark(b, H(1).u(color as u64));
        }
    }
    fn clear(&mut self, r: Rect) {
        let b = self.s.c.visible(cr(r));
        self.mark(b, H(2));
    }
    fn clip(&mut self, r: Option<Rect>) {
        self.s.clip(r);
    }
    fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
        let c = &*self.s.c;
        let r = cr(r);
        let b = c.visible(r);
        let Some((c0, r0, nc, nr)) = self.t.span(b) else { return };
        // each tile its own colours, so a large card that changes in a corner is drawn again there
        let mut acc = vec![0u64; (nc * nr) as usize];
        c.round_colors(r, radius, |x, y, d| paint(x, y, d), |x, y, col| {
            let k = (((y >> SHIFT) - r0) * nc + ((x >> SHIFT) - c0)) as usize;
            acc[k] = (acc[k] ^ col as u64).wrapping_mul(K);
        });
        let h = H(3).rect(c.phys(r)).f(radius);
        self.orders += 1;
        for tr in 0..nr {
            for tc in 0..nc {
                let a = acc[(tr * nc + tc) as usize];
                let tile = CRect::new((c0 + tc) << SHIFT, (r0 + tr) << SHIFT, TILE, TILE).intersect(&b);
                self.t.mark(tile, h.u(a));
            }
        }
    }
    fn glass(&mut self, r: Rect, radius: f32, dark: f32, glow: f32) {
        let r = cr(r);
        let b = self.s.c.visible(r);
        let h = H(4).rect(self.s.c.phys(r)).f(radius).f(dark).f(glow);
        self.mark(b, h);
    }
    fn water(&mut self, r: Rect, radius: f32, tint: (u8, u8, u8), tint_a: f32) {
        let c = &*self.s.c;
        let pr = c.phys(cr(r));
        let draws = c.visible(cr(r));
        // what Canvas::water reads: its rectangle grown by its band (at most 16 units) and two
        let reads = c.visible_px(pr.grow((16.0 * c.scale).ceil() as i32 + 3));
        let h = H(5).rect(pr).f(radius).rgb(tint).f(tint_a).u(c.see_through as u64);
        if !draws.is_empty() {
            self.readers.push(Reader { draws, reads });
        }
        self.mark(draws, h);
    }
    fn text(&mut self, s: &str, size: f32, x: i32, baseline: i32, color: (u8, u8, u8), bold: bool) -> f32 {
        let w = self.s.width(s, size, bold);
        self.words(x, baseline, w, size * phai_display::shell::text_k(), H(6).s(s).f(size).i(x).i(baseline).rgb(color).u(bold as u64));
        w
    }
    fn width(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        self.s.width(s, size, bold)
    }
    fn text_face(&mut self, face: &str, s: &str, size: f32, x: i32, baseline: i32, color: (u8, u8, u8), bold: bool) -> f32 {
        let w = self.s.width_face(face, s, size, bold);
        self.words(x, baseline, w, size * phai_display::shell::text_k(), H(7).s(face).s(s).f(size).i(x).i(baseline).rgb(color).u(bold as u64));
        w
    }
    fn width_face(&mut self, face: &str, s: &str, size: f32, bold: bool) -> f32 {
        self.s.width_face(face, s, size, bold)
    }
    fn text_run(&mut self, f: &phai_surface::RunFace, s: &str, x: i32, baseline: i32, color: (u8, u8, u8)) -> f32 {
        let w = self.s.width_run(f, s);
        let h = H(8).s(f.face.unwrap_or("\u{0}")).f(f.size).u(f.bold as u64).u(f.italic as u64).s(s).i(x).i(baseline).rgb(color);
        // its exact size: the desktop's text size does not change it
        self.words(x, baseline, w, f.size, h);
        w
    }
    fn width_run(&mut self, f: &phai_surface::RunFace, s: &str) -> f32 {
        self.s.width_run(f, s)
    }
    fn metrics_run(&mut self, f: &phai_surface::RunFace) -> Option<phai_surface::RunMetrics> {
        self.s.metrics_run(f)
    }
    fn stand_in_for(&mut self, face: &str) -> Option<String> {
        self.s.stand_in_for(face)
    }
    fn icon(&mut self, name: &str, x: i32, y: i32, color: (u8, u8, u8)) {
        // an icon it does not have is not drawn
        let Some((_, w, h)) = self.s.look.icons.get(name) else { return };
        let (w, h) = (*w as i32, *h as i32);
        let (px, py) = self.s.c.phys_at(x, y);
        let b = self.s.c.visible_px(CRect::new(px, py, w, h));
        self.mark(b, H(9).s(name).i(x).i(y).rgb(color));
    }
    fn scale(&self) -> f32 {
        self.s.scale()
    }
    fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: Rect) {
        let c = &*self.s.c;
        // as Surface::image: at its own size copied at the physical point, else scaled into dest
        let b = if dest.w == w as i32 && dest.h == h as i32 {
            let (px, py) = c.phys_at(dest.x, dest.y);
            c.visible_px(CRect::new(px, py, w as i32, h as i32))
        } else {
            c.visible(cr(dest))
        };
        let hh = H(10).rect(cr(dest)).u(w as u64).u(h as u64).bytes(rgba);
        self.mark(b, hh);
    }
    fn stops(&mut self, s: &str) -> Vec<usize> {
        self.s.stops(s)
    }
    fn breaks(&mut self, s: &str) -> Vec<usize> {
        self.s.breaks(s)
    }
}

/// The painter that draws a frame into the rectangles that changed: each order laid into each
/// rectangle in turn, the canvas held to it ([`Canvas::band`]); asked a size, it asks once.
struct Banded<'a, 'b> {
    s: Surface<'a>,
    bands: &'b [CRect],
}

impl Banded<'_, '_> {
    fn each<R: Default>(&mut self, mut f: impl FnMut(&mut Surface<'_>) -> R) -> R {
        let mut r = R::default();
        for &b in self.bands {
            self.s.c.band = Some(b);
            r = f(&mut self.s);
        }
        r
    }
}

impl Painter for Banded<'_, '_> {
    fn fill(&mut self, r: Rect, color: u32) {
        self.each(|s| s.fill(r, color))
    }
    fn clear(&mut self, r: Rect) {
        self.each(|s| s.clear(r))
    }
    fn clip(&mut self, r: Option<Rect>) {
        self.s.clip(r);
    }
    fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
        self.each(|s| s.round(r, radius, &mut *paint))
    }
    fn glass(&mut self, r: Rect, radius: f32, dark: f32, glow: f32) {
        self.each(|s| s.glass(r, radius, dark, glow))
    }
    fn water(&mut self, r: Rect, radius: f32, tint: (u8, u8, u8), tint_a: f32) {
        self.each(|s| s.water(r, radius, tint, tint_a))
    }
    fn text(&mut self, t: &str, size: f32, x: i32, baseline: i32, color: (u8, u8, u8), bold: bool) -> f32 {
        let w = self.s.width(t, size, bold);
        self.each(|s| {
            s.text(t, size, x, baseline, color, bold);
        });
        w
    }
    fn width(&mut self, t: &str, size: f32, bold: bool) -> f32 {
        self.s.width(t, size, bold)
    }
    fn text_face(&mut self, face: &str, t: &str, size: f32, x: i32, baseline: i32, color: (u8, u8, u8), bold: bool) -> f32 {
        let w = self.s.width_face(face, t, size, bold);
        self.each(|s| {
            s.text_face(face, t, size, x, baseline, color, bold);
        });
        w
    }
    fn width_face(&mut self, face: &str, t: &str, size: f32, bold: bool) -> f32 {
        self.s.width_face(face, t, size, bold)
    }
    fn text_run(&mut self, f: &phai_surface::RunFace, t: &str, x: i32, baseline: i32, color: (u8, u8, u8)) -> f32 {
        let w = self.s.width_run(f, t);
        self.each(|s| {
            s.text_run(f, t, x, baseline, color);
        });
        w
    }
    fn width_run(&mut self, f: &phai_surface::RunFace, t: &str) -> f32 {
        self.s.width_run(f, t)
    }
    fn metrics_run(&mut self, f: &phai_surface::RunFace) -> Option<phai_surface::RunMetrics> {
        self.s.metrics_run(f)
    }
    fn stand_in_for(&mut self, face: &str) -> Option<String> {
        self.s.stand_in_for(face)
    }
    fn icon(&mut self, name: &str, x: i32, y: i32, color: (u8, u8, u8)) {
        self.each(|s| s.icon(name, x, y, color))
    }
    fn scale(&self) -> f32 {
        self.s.scale()
    }
    fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: Rect) {
        self.each(|s| s.image(rgba, w, h, dest))
    }
    fn stops(&mut self, t: &str) -> Vec<usize> {
        self.s.stops(t)
    }
    fn breaks(&mut self, t: &str) -> Vec<usize> {
        self.s.breaks(t)
    }
}

/// The window's buffer: the last frame's tiles, and what the whole window depends on.
#[derive(Default)]
pub struct Buffer {
    tiles: Option<Tiles>,
    key: u64,
    /// The frosted wallpaper of the last frame, kept so that a new one is never at its address.
    frosted: Option<Arc<Vec<u32>>>,
    whole: bool,
    /// The last frame's numbers: orders walked, the time the walk took and the drawing.
    pub orders: usize,
    pub walked: std::time::Duration,
    pub drew: std::time::Duration,
}

impl Buffer {
    pub fn new() -> Buffer {
        Buffer::default()
    }

    /// The next frame drawn whole (the window was uncovered, or something outside what the buffer
    /// sees changed how it looks).
    pub fn invalidate(&mut self) {
        self.whole = true;
    }

    /// What the whole window depends on: a change in any of them draws it all.
    fn key(c: &Canvas, look: &Look, t: &Theme, scale: f32) -> u64 {
        let ground = if t.glass { GROUND.with(|g| g.get()) } else { Ground::Solid };
        H(11)
            .u(c.w as u64)
            .u(c.h as u64)
            .f(c.scale)
            .f(scale)
            .f(look.scale)
            .f(phai_display::shell::text_k())
            .f(phai_surface::desktop::points().unwrap_or(0.0))
            .s(&format!("{t:?} {ground:?}"))
            .u(Arc::as_ptr(&look.frosted) as usize as u64)
            .u(look.frosted.len() as u64)
            .u(look.regular.len() as u64 * 31 + look.bold.len() as u64)
            .0
    }

    /// Draws the program's window into `c` as [`render_at`] does, then `extra` over it (a frameless
    /// window's buttons and edge, in device pixels), drawing again only what changed since the last
    /// frame it drew into this canvas; tells what it drew.
    pub fn render(&mut self, c: &mut Canvas, look: &mut Look, prog: &mut dyn Program, springs: Option<&Springs>, scale: f32, extra: &mut dyn FnMut(&mut dyn Painter)) -> Damage {
        crate::drawn::frost_for(c, look, &prog.live().theme);
        let key = Buffer::key(c, look, &prog.live().theme, scale);
        let size = (c.w as i32, c.h as i32);
        let mut tiles = Tiles::new(c.w, c.h);
        let mut readers = Vec::new();
        // walked: the ground is in the key; everything over it is hashed
        let t0 = std::time::Instant::now();
        let (clip, outer) = (c.clip, c.outer_clip.take());
        c.band = None;
        let orders = {
            let mut r = Record { s: Surface { c: &mut *c, look: &mut *look }, t: &mut tiles, readers: &mut readers, orders: 0 };
            scene(&mut r, size, prog, springs, scale);
            extra(&mut r);
            r.orders
        };
        (c.clip, c.outer_clip) = (clip, outer);
        self.orders = orders;
        self.walked = t0.elapsed();
        let t1 = std::time::Instant::now();
        let same = !self.whole && self.key == key && self.tiles.as_ref().is_some_and(|t| t.v.len() == tiles.v.len() && (t.cols, t.rows) == (tiles.cols, tiles.rows));
        let damage = if same {
            let old = self.tiles.as_ref().map(|t| t.v.as_slice()).unwrap_or(&[]);
            let rects = changed(&tiles, old, &readers, c.w as i32, c.h as i32);
            let area: i64 = rects.iter().map(|r| r.w as i64 * r.h as i64).sum();
            if area as f32 > WHOLE * (c.w * c.h) as f32 {
                None
            } else {
                Some(Damage { full: false, rects })
            }
        } else {
            None
        };
        let damage = match damage {
            Some(d) => {
                // one walk, each order laid into every rectangle in turn (they never overlap)
                let theme = prog.live().theme;
                for &b in &d.rects {
                    c.band = Some(b);
                    ground_in(c, look, &theme);
                }
                c.band = None;
                let mut s = Banded { s: Surface { c: &mut *c, look: &mut *look }, bands: &d.rects };
                scene(&mut s, size, prog, springs, scale);
                extra(&mut s);
                s.s.c.band = None;
                d
            }
            None => {
                draw_all(c, look, prog, springs, scale, extra);
                Damage::all(c)
            }
        };
        self.drew = t1.elapsed();
        self.tiles = Some(tiles);
        self.key = key;
        self.frosted = Some(look.frosted.clone());
        self.whole = false;
        damage
    }
}

/// The ground, the window and `extra`, drawn (inside the canvas's band, when it has one).
fn draw_all(c: &mut Canvas, look: &mut Look, prog: &mut dyn Program, springs: Option<&Springs>, scale: f32, extra: &mut dyn FnMut(&mut dyn Painter)) {
    ground_in(c, look, &prog.live().theme);
    let size = (c.w as i32, c.h as i32);
    let mut s = Surface { c, look };
    scene(&mut s, size, prog, springs, scale);
    extra(&mut s);
}

/// The tiles that differ from `old` (and the water over them) as at most [`MOST`] rectangles, each
/// holding whole every drop of water it meets with what that drop reads.
fn changed(t: &Tiles, old: &[u64], readers: &[Reader], w: i32, h: i32) -> Vec<CRect> {
    let mut on: Vec<bool> = t.v.iter().zip(old).map(|(a, b)| a != b).collect();
    // water over a change below it is drawn again (it bends what it reads)
    let mut again = true;
    while again {
        again = false;
        for rd in readers {
            let Some((c0, r0, nc, nr)) = t.span(rd.reads) else { continue };
            let hit = (r0..r0 + nr).any(|r| (c0..c0 + nc).any(|c| on[(r * t.cols + c) as usize]));
            if !hit {
                continue;
            }
            if let Some((c0, r0, nc, nr)) = t.span(rd.draws) {
                for r in r0..r0 + nr {
                    for c in c0..c0 + nc {
                        let k = (r * t.cols + c) as usize;
                        if !on[k] {
                            on[k] = true;
                            again = true;
                        }
                    }
                }
            }
        }
    }
    // runs of tiles along each row, joined with the same run in the row below
    let mut rects: Vec<(i32, i32, i32, i32)> = Vec::new(); // col0, row0, col1 (exclusive), row1 (exclusive)
    let mut open: Vec<usize> = Vec::new();
    for r in 0..t.rows {
        let mut runs = Vec::new();
        let mut c = 0;
        while c < t.cols {
            if on[(r * t.cols + c) as usize] {
                let s = c;
                while c < t.cols && on[(r * t.cols + c) as usize] {
                    c += 1;
                }
                runs.push((s, c));
            } else {
                c += 1;
            }
        }
        let mut next_open = Vec::new();
        for (s, e) in runs {
            match open.iter().position(|&i| rects[i].0 == s && rects[i].2 == e && rects[i].3 == r) {
                Some(p) => {
                    let i = open[p];
                    rects[i].3 = r + 1;
                    next_open.push(i);
                }
                None => {
                    rects.push((s, r, e, r + 1));
                    next_open.push(rects.len() - 1);
                }
            }
        }
        open = next_open;
    }
    let full = CRect::new(0, 0, w, h);
    let mut out: Vec<CRect> = rects.iter().map(|&(c0, r0, c1, r1)| CRect::new(c0 << SHIFT, r0 << SHIFT, (c1 - c0) << SHIFT, (r1 - r0) << SHIFT).intersect(&full)).filter(|r| !r.is_empty()).collect();
    // many: one span a row, then joined downward (as many as rows at most)
    if out.len() > 4 * MOST {
        let mut rows: Vec<CRect> = Vec::new();
        for r in out {
            match rows.iter_mut().find(|q| q.y == r.y && q.h == r.h) {
                Some(q) => *q = q.union(&r),
                None => rows.push(r),
            }
        }
        out = rows;
    }
    loop {
        let mut moved = false;
        // a drop of water drawn again is drawn whole, with all it reads
        for r in out.iter_mut() {
            for rd in readers {
                if !r.intersect(&rd.draws).is_empty() {
                    let u = r.union(&rd.reads).union(&rd.draws).intersect(&full);
                    if u != *r {
                        *r = u;
                        moved = true;
                    }
                }
            }
        }
        // rectangles that overlap: one
        'join: for i in 0..out.len() {
            for j in i + 1..out.len() {
                if !out[i].intersect(&out[j]).is_empty() {
                    out[i] = out[i].union(&out[j]);
                    out.swap_remove(j);
                    moved = true;
                    break 'join;
                }
            }
        }
        // too many: the two that cost least joined
        if !moved && out.len() > MOST {
            let mut best = (i64::MAX, 0, 1);
            for i in 0..out.len() {
                for j in i + 1..out.len() {
                    let u = out[i].union(&out[j]);
                    let cost = u.w as i64 * u.h as i64 - out[i].w as i64 * out[i].h as i64 - out[j].w as i64 * out[j].h as i64;
                    if cost < best.0 {
                        best = (cost, i, j);
                    }
                }
            }
            out[best.1] = out[best.1].union(&out[best.2]);
            out.swap_remove(best.2);
            moved = true;
        }
        if !moved {
            break;
        }
    }
    out
}

/// The window drawn through `p` (`w` x `h` device pixels, over the ground): the form at `scale`, the
/// program's drawing, what lies over it.
pub(crate) fn scene(p: &mut dyn Painter, (w, h): (i32, i32), prog: &mut dyn Program, springs: Option<&Springs>, scale: f32) {
    if (scale - 1.0).abs() > 0.01 {
        let area = Rect::new(0, 0, (w as f32 / scale).round() as i32, (h as f32 / scale).round() as i32);
        let mut s = Scaled { inner: p, scale };
        body(&mut s, prog, springs, area);
    } else {
        body(p, prog, springs, Rect::new(0, 0, w, h));
    }
}

fn body(p: &mut dyn Painter, prog: &mut dyn Program, springs: Option<&Springs>, area: Rect) {
    let form = *prog.form();
    // a form that scrolls: what the program asked to be seen (its message), in view before drawing
    form.scroll_to_asked(area, prog.live_mut());
    phai_surface::draw(p, &form, area, prog.live(), springs);
    prog.paint(p, area);
    // over the program's own drawing: floating labels, an open menu, a dialog (its preview the program's)
    let live = prog.live().clone();
    phai_surface::draw_over_with(p, &form, area, &live, springs, &mut |p, id, r| prog.paint_part(p, id, r));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture's check sees one byte changed anywhere: in each of the four lanes, in the bytes
    /// past the last whole step, and a picture of another length.
    #[test]
    fn a_picture_changed_anywhere_is_seen() {
        let pic: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 251) as u8).collect();
        let first = H(1).bytes(&pic).0;
        assert_eq!(H(1).bytes(&pic).0, first, "the same picture, the same check");
        for at in [0, 8, 16, 24, 31, 500, 991, 999] {
            let mut p = pic.clone();
            p[at] ^= 0x80;
            assert_ne!(H(1).bytes(&p).0, first, "byte {at}");
        }
        assert_ne!(H(1).bytes(&pic[..999]).0, first, "shorter");
    }
    use phai_surface::{Dialog, Kind, List, Menu, MenuItem, Row, LEFT, TOP};

    /// A form of every kind, over each other in places, and a program that draws its own page
    /// (words, a block that moves, a picture, a drop of water) from its state.
    struct P(&'static Form<'static>, Live, Vec<String>, i32);

    impl Program for P {
        fn form(&self) -> &Form<'static> {
            self.0
        }
        fn live(&self) -> &Live {
            &self.1
        }
        fn live_mut(&mut self) -> &mut Live {
            &mut self.1
        }
        fn clicked(&mut self, c: &Control<'static>) {
            self.2.push(format!("กด {}", c.id));
        }
        fn paint(&mut self, p: &mut dyn Painter, _area: Rect) {
            let page = Rect::new(20, 300, 360, 150);
            p.fill(page, rgba(250, 250, 245, 255));
            for (i, line) in self.2.iter().rev().take(5).enumerate() {
                p.text(line, 14.0, page.x + 10, page.y + 22 + 22 * i as i32, (20, 20, 20), i == 0);
            }
            p.fill(Rect::new(page.x + self.3 % 300, page.y + 120, 40, 12), rgba(200, 40, 40, 200));
            let shade = (self.3 * 37 % 255) as u8;
            let pic: Vec<u8> = (0..16 * 16).flat_map(|i| [shade, (i % 255) as u8, 90, 255]).collect();
            p.image(&pic, 16, 16, Rect::new(page.right() - 30, page.y + 8, 16, 16));
            p.water(Rect::new(page.x + 200 + (self.3 % 7) * 3, page.y + 60, 90, 40), 14.0, (40, 160, 120), 0.2);
        }
    }

    fn form() -> &'static Form<'static> {
        let ctl = |kind, id, text, bounds, class| Control { kind, id, text, bounds, anchor: LEFT | TOP, class, image: "", font_size: 0, bold: false, on_click: "" };
        let controls: &'static [Control<'static>] = Box::leak(Box::new([
            ctl(Kind::Panel, "card", "", [8, 8, 384, 120], "card"),
            ctl(Kind::Label, "l", "ป้ายชื่อ ภาษาไทย ที่ยาวพอ", [16, 14, 220, 24], "heading"),
            ctl(Kind::Button, "p", "ตกลง", [16, 44, 110, 34], "primary"),
            ctl(Kind::Button, "b", "ยกเลิก", [134, 44, 110, 34], ""),
            ctl(Kind::Button, "f", "แบน", [252, 44, 80, 34], "flat"),
            ctl(Kind::Edit, "e", "พิมพ์ที่นี่", [16, 88, 200, 30], ""),
            ctl(Kind::Check, "k", "เปิด", [226, 88, 80, 26], "switch"),
            ctl(Kind::Check, "k2", "ติ๊ก", [310, 88, 80, 26], ""),
            ctl(Kind::Combo, "c", "องศา\nเรเดียน", [16, 134, 150, 28], "segmented"),
            ctl(Kind::Combo, "c2", "หนึ่ง\nสอง\nสาม", [176, 134, 150, 28], ""),
            ctl(Kind::List, "li", "", [16, 170, 200, 110], "compact"),
            ctl(Kind::Panel, "ln", "", [224, 170, 1, 110], "line"),
            ctl(Kind::Progress, "pr", "", [234, 172, 150, 14], ""),
            ctl(Kind::Slider, "sl", "", [234, 196, 150, 24], ""),
            ctl(Kind::Text, "t", "หลายบรรทัด", [234, 226, 150, 54], ""),
            ctl(Kind::Picture, "pic", "", [340, 14, 40, 26], ""),
            // over the program's page: a label of its own
            ctl(Kind::Label, "over", "ป้ายลอย", [300, 420, 80, 20], "float"),
        ]));
        Box::leak(Box::new(Form { name: "T", title: "", size: [400, 470], controls }))
    }

    /// A small random number source (xorshift), the same run every time.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
    }

    /// The window's own buttons over its top-right corner (as win.rs draws them): lit under the pointer.
    fn buttons(p: &mut dyn Painter, w: i32, ptr: (i32, i32)) {
        for i in 0..3 {
            let r = Rect::new(w - 3 * 46 + i * 46, 0, 46, 30);
            if r.contains(ptr.0, ptr.1) {
                p.fill(r, if i == 2 { rgba(232, 17, 35, 255) } else { rgba(255, 255, 255, 28) });
            }
            p.fill(Rect::new(r.x + 18, r.y + 15, 10, 1), rgba(225, 240, 232, 255));
        }
    }

    /// Random events (the pointer, presses, keys, the caret, menus, dialogs, springs, the program's
    /// own drawing, a new size, scale, theme and ground) and after each the buffer's picture is the
    /// whole window's drawn afresh, pixel for pixel; and it draws much less than the whole.
    #[test]
    fn the_buffer_is_the_whole_window_drawn_at_every_step() {
        let mut live = Live::default();
        live.lists.insert("li".into(), List { rows: (0..8).map(|i| Row::new(&i.to_string(), &format!("แถว {i}")).more("รายละเอียด")).collect(), chosen: Some(0), compact: true, ..List::default() });
        live.value.insert("pr".into(), 0.3);
        live.value.insert("sl".into(), 0.6);
        live.set_items("c", vec!["องศา".into(), "เรเดียน".into()]);
        live.choose("c", Some(0));
        let mut p = P(form(), live, vec!["บรรทัดแรก".into()], 0);
        let mut rng = Rng(0x5EED_1234_ABCD);
        let mut springs = Springs::default();
        let (mut w, mut h, mut scale) = (400usize, 470usize, 1.0f32);
        let mut c = Canvas::new(w, h);
        let mut look = phai_display::look(w, h);
        // the whole window drawn afresh each step, and a painter for presses: looks of their own
        let mut lk = phai_display::look(w, h);
        let mut lp = phai_display::look(w, h);
        let mut buf = Buffer::new();
        let mut ptr = (-1, -1);
        let (mut drawn, mut whole, mut partial) = (0i64, 0i64, 0);
        // 250 steps each run (PHAI_BUFFER_STEPS for more: 600 passed when it was written)
        let steps: usize = std::env::var("PHAI_BUFFER_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(250);
        for step in 0..steps {
            let area = Rect::new(0, 0, (w as f32 / scale).round() as i32, (h as f32 / scale).round() as i32);
            match rng.below(20) {
                0..=6 => {
                    ptr = (rng.below(area.w as u64 + 20) as i32 - 10, rng.below(area.h as u64 + 20) as i32 - 10);
                    moved(&mut p, area, ptr.0, ptr.1);
                }
                7 | 8 => {
                    let mut scratch = Canvas::new(w, h);
                    let mut s = Surface { c: &mut scratch, look: &mut lp };
                    let mut sc = Scaled { inner: &mut s, scale };
                    press(&mut p, &mut sc, area, ptr.0, ptr.1, phai_input::BTN_LEFT as u32, true);
                    press(&mut p, &mut sc, area, ptr.0, ptr.1, phai_input::BTN_LEFT as u32, false);
                }
                9 => {
                    p.1.focus = Some("e".into());
                    let ch = ['ก', 'ไ', 'ผ', '่', 'a', ' '][rng.below(6) as usize];
                    key(&mut p, Key::Char(ch), None);
                }
                10 => p.1.phase += 0.25 + rng.below(4) as f32 * 0.1,
                11 => {
                    p.1.menu = if p.1.menu.is_some() { None } else { Some(Menu::new(vec![MenuItem::new("a", "เปิด"), MenuItem::new("b", "บันทึก"), MenuItem::new("c", "ปิด")], 60 + rng.below(200) as i32, 40 + rng.below(200) as i32)) };
                }
                12 => p.1.dialog = if p.1.dialog.is_some() { None } else { Some(Dialog::alert("บอก", "ข้อความในกล่อง", "ตกลง")) },
                13 => {
                    p.3 += 1 + rng.below(40) as i32;
                    if rng.below(3) == 0 {
                        p.2.push(format!("บรรทัดที่ {step}"));
                    }
                }
                14 => {
                    let v = rng.below(100) as f32 / 100.0;
                    p.1.value.insert("pr".into(), v);
                }
                15 => {
                    // a new size, or the screen's scale
                    if rng.below(2) == 0 {
                        (w, h) = (360 + rng.below(80) as usize, 430 + rng.below(80) as usize);
                    } else {
                        scale = if scale == 1.0 { 1.5 } else { 1.0 };
                        (w, h) = ((400.0 * scale) as usize, (470.0 * scale) as usize);
                    }
                    c = Canvas::new(w, h);
                    look = phai_display::look(w, h);
                    lk = phai_display::look(w, h);
                    lp = phai_display::look(w, h);
                }
                16 => p.1.theme = [Theme::PHAI, Theme::LIGHT, Theme::DARK][rng.below(3) as usize],
                17 => set_ground([Ground::Solid, Ground::Clear][rng.below(2) as usize]),
                18 => {
                    if p.1.checked.contains("k") {
                        p.1.checked.remove("k");
                    } else {
                        p.1.checked.insert("k".into());
                    }
                }
                _ => {}
            }
            // the springs, as the window's loop aims and steps them
            let form = *p.form();
            let on = form.hover_keys(area, p.live(), ptr.0, ptr.1);
            for k in &on {
                springs.aim(k, 1.0);
            }
            springs.rest_all_but(&on);
            form.aim(p.live(), &mut springs);
            springs.step(0.016 * (1 + rng.below(3)) as f32);
            let dev_ptr = ((ptr.0 as f32 * scale) as i32, (ptr.1 as f32 * scale) as i32);
            let d = buf.render(&mut c, &mut look, &mut p, Some(&springs), scale, &mut |q| buttons(q, w as i32, dev_ptr));
            drawn += d.pixels();
            if d.full {
                whole += 1;
            } else {
                partial += 1;
            }
            let mut fresh = Canvas::new(w, h);
            render_at(&mut fresh, &mut lk, &mut p, Some(&springs), scale);
            buttons(&mut Surface { c: &mut fresh, look: &mut lk }, w as i32, dev_ptr);
            if let Some(i) = (0..c.px.len()).find(|&i| c.px[i] != fresh.px[i]) {
                let _ = save_png(&c, &std::env::temp_dir().join("buffer-got.png"));
                let _ = save_png(&fresh, &std::env::temp_dir().join("buffer-want.png"));
                panic!("step {step}: pixel ({}, {}) is {:08x}, the whole window drawn gives {:08x}; damage {:?}", i % w, i / w, c.px[i], fresh.px[i], d);
            }
        }
        set_ground(Ground::Solid);
        let all = (steps as i64) * (400 * 470);
        eprintln!("buffer: {partial} frames in part, {whole} whole, {} % of the pixels drawn", drawn * 100 / all.max(1));
        assert!(partial > steps / 2, "most frames drawn in part ({partial})");
    }
}
