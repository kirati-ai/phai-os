//! Pixels the CPU draws (desktop/docs/plan.md stage 2): a picture of 0x00RRGGBB, a clip rectangle
//! every drawing keeps to, premultiplied alpha blending, rounded rectangles with soft edges from
//! their signed distance, soft shadows, client pictures, the water-drop glass of Phai's look
//! (blueprint 2.6: a dark clear pane over a blurred background, a bright upper rim, a darker lower
//! one, an emerald glow), icons and text.

use phai_font::shape::{draw, Cache};
use phai_font::Font;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    /// What both cover. Where they do not meet it has neither width nor height: with one of them left, a drawing went
    /// through its rows, each of nothing, from a place past the picture's end.
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (w, h) = (self.right().min(o.right()) - x, self.bottom().min(o.bottom()) - y);
        if w <= 0 || h <= 0 {
            return Rect { x, y, w: 0, h: 0 };
        }
        Rect { x, y, w, h }
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect { x, y, w: self.right().max(o.right()) - x, h: self.bottom().max(o.bottom()) - y }
    }
    pub fn grow(&self, d: i32) -> Rect {
        Rect { x: self.x - d, y: self.y - d, w: self.w + 2 * d, h: self.h + 2 * d }
    }
}

/// `a` (premultiplied ARGB) over `d` (opaque RGB).
#[inline]
pub fn over(d: u32, a: u32) -> u32 {
    let al = a >> 24;
    if al == 255 {
        return a;
    }
    if al == 0 && a & 0xFF_FFFF == 0 {
        return d;
    }
    let inv = 255 - al;
    let ch = |s: u32| -> u32 {
        let dc = (d >> s) & 0xFF;
        let sc = (a >> s) & 0xFF;
        ((sc + div255(dc * inv)).min(255)) << s
    };
    // alpha too (source over: a + d * (1 - a)), so what is drawn over a see-through place
    // (Canvas::clear) keeps how see-through it is; Windows' GDI and the screen ignore it
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// `(v + 127) / 255` for v up to 255 * 255, without dividing: (t + t / 256) / 256 with t = v + 128
/// is the same for every such v (the test `div255_is_exact` checks all of them).
#[inline]
pub fn div255(v: u32) -> u32 {
    let t = v + 128;
    (t + (t >> 8)) >> 8
}

/// A color with alpha (0-255), premultiplied.
#[inline]
pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let m = |c: u8| (c as u32 * a as u32 + 127) / 255;
    (a as u32) << 24 | m(r) << 16 | m(g) << 8 | m(b)
}

/// A premultiplied color scaled by coverage (0.0-1.0).
#[inline]
pub fn scale(c: u32, k: f32) -> u32 {
    let k = (k.clamp(0.0, 1.0) * 256.0) as u32;
    let s = |sh: u32| (((c >> sh) & 0xFF) * k >> 8) << sh;
    s(24) | s(16) | s(8) | s(0)
}

/// The genie's two moves at step `t`: how far its sides are bent toward the tile, and how far the picture has slid
/// into it (each 0 to 1). The second starts before the first is over, so nothing stands still between them, and
/// it only gets faster: the picture drops into the tile, and coming out it settles gently.
pub fn pour(t: f32) -> (f32, f32) {
    let t = t.clamp(0.0, 1.0);
    let s = (t / 0.5).min(1.0);
    let x = ((t - 0.15) / 0.85).max(0.0);
    (s * s * (3.0 - 2.0 * s), x * x * (1.6 - 0.6 * x))
}

#[inline]
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = (t.clamp(0.0, 1.0) * 256.0) as u32;
    let c = |s: u32| ((((a >> s) & 0xFF) * (256 - t) + ((b >> s) & 0xFF) * t) >> 8) << s;
    // alpha too: a see-through window's edge stays see-through (premultiplied stays valid)
    c(24) | c(16) | c(8) | c(0)
}

/// A picture: its pixels, its width and its height.
pub type Pic<'a> = (&'a [u32], usize, usize);

/// How much of a picture is drawn, from its upper left: as far as it is solid along a row near its top and a column near its left.
pub fn solid_part(pic: Pic<'_>) -> (usize, usize) {
    let (px, w, h) = pic;
    if w == 0 || h == 0 || px.len() < w * h {
        return (0, 0);
    }
    let (row, col) = (24.min(h / 2), 24.min(w / 2));
    let solid = |p: u32| p >> 24 == 255;
    let wide = (0..w).rev().find(|&x| solid(px[row * w + x])).map_or(0, |x| x + 1);
    let high = (0..h).rev().find(|&y| solid(px[y * w + col])).map_or(0, |y| y + 1);
    (wide, high)
}

/// `k` parts of 256 of a pixel, all four of its bytes.
fn part(p: u32, k: u32) -> u32 {
    ((p >> 8 & 0x00FF_00FF) * k & 0xFF00_FF00) | ((p & 0x00FF_00FF) * k >> 8 & 0x00FF_00FF)
}

/// A row without the small things in it (a button, words, a scroll bar's handle): each run narrower than `least` takes the colour
/// of the wide one before it, but where it is of a wide one's colour itself (the page between two buttons). A row with no wide runs (the wallpaper through glass) stays as it is.
fn ground(row: &[u32], least: usize) -> Vec<u32> {
    let near = |a: u32, b: u32| (0..4).all(|i| (a >> (8 * i) & 255).abs_diff(b >> (8 * i) & 255) <= 6);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (x, &p) in row.iter().enumerate() {
        match runs.last_mut() {
            Some(r) if near(row[r.0], p) => r.1 = x + 1,
            _ => runs.push((x, x + 1)),
        }
    }
    let wide = |r: &(usize, usize)| r.1 - r.0 >= least;
    if runs.iter().filter(|r| wide(r)).map(|r| r.1 - r.0).sum::<usize>() * 2 < row.len() {
        return row.to_vec();
    }
    // no more of them than the row has widths of `least`
    let grounds: Vec<u32> = runs.iter().filter(|r| wide(r)).map(|r| row[r.0]).collect();
    let mut now = grounds.first().copied().unwrap_or(0);
    let mut out = Vec::with_capacity(row.len());
    for r in &runs {
        if grounds.iter().any(|&g| near(g, row[r.0])) {
            now = row[r.0];
        }
        out.resize(r.1, now);
    }
    out
}

/// A row of a window `out` wide, out of the row of a picture of it of another width: see [`Canvas::picture_fitted`].
fn fit_row(out: &mut [u32], row: &[u32], edge: usize, title: Option<(usize, usize, usize)>) {
    let (dw, pw) = (out.len(), row.len());
    // from the left as far as it goes, then the same column again
    let left = |out: &mut [u32], to: usize| {
        let n = out.len().min(to);
        out[..n].copy_from_slice(&row[..n]);
        out[n..].fill(row[to.max(1) - 1]);
    };
    // the same toward the right edge
    let right = |out: &mut [u32], from: usize| {
        let n = out.len().min(pw - from);
        let gap = out.len() - n;
        out[..gap].fill(row[from]);
        out[gap..].copy_from_slice(&row[pw - n..]);
    };
    let least = dw.min(pw) / 2;
    match title.filter(|t| least > t.1 + edge) {
        Some((_, lights, half)) => {
            let half = half.min(least - lights);
            let (l, rest) = out.split_at_mut(dw / 2 - half);
            let (m, r) = rest.split_at_mut(2 * half);
            left(l, pw / 2 - half);
            m.copy_from_slice(&row[pw / 2 - half..pw / 2 + half]);
            right(r, pw / 2 + half);
        }
        None => {
            let (l, r) = out.split_at_mut(dw - edge);
            left(l, pw - edge);
            r.copy_from_slice(&row[pw - edge..]);
        }
    }
}

/// The signed distance from (px, py) to a rounded rectangle (negative inside).
#[inline]
pub fn round_rect_distance(r: &Rect, radius: f32, px: f32, py: f32) -> f32 {
    let (hw, hh) = (r.w as f32 / 2.0, r.h as f32 / 2.0);
    let radius = radius.min(hw).min(hh);
    let qx = (px - (r.x as f32 + hw)).abs() - (hw - radius);
    let qy = (py - (r.y as f32 + hh)).abs() - (hh - radius);
    // beside a straight edge the distance is that edge's; only near a corner a square root
    let outside = if qx <= 0.0 || qy <= 0.0 { qx.max(qy).max(0.0) } else { (qx * qx + qy * qy).sqrt() };
    outside + qx.max(qy).min(0.0) - radius
}

/// The pixels of a rounded rectangle `r` (physical, `radius` physical) inside `c`, each asked of
/// `paint` (logical place and distance at scale `sc`) and given to `put` with its edge's coverage.
#[inline(always)]
fn round_px(c: Rect, r: Rect, radius: f32, sc: f32, paint: &mut impl FnMut(i32, i32, f32) -> u32, mut put: impl FnMut(i32, i32, u32)) {
    let inner = radius.ceil() as i32 + 1;
    for y in c.y..c.bottom() {
        let near_y = y < r.y + inner || y >= r.bottom() - inner;
        for x in c.x..c.right() {
            let near = near_y || x < r.x + inner || x >= r.right() - inner;
            let (cov, d) = if near {
                let d = round_rect_distance(&r, radius, x as f32 + 0.5, y as f32 + 0.5);
                ((0.5 - d).clamp(0.0, 1.0), d)
            } else {
                (1.0, -radius)
            };
            if cov <= 0.0 {
                continue;
            }
            let col = if sc == 1.0 { paint(x, y, d) } else { paint((x as f32 / sc).floor() as i32, (y as f32 / sc).floor() as i32, d / sc) };
            put(x, y, if cov < 1.0 { scale(col, cov) } else { col });
        }
    }
}

/// What glass is shaded toward and how much (of 256), for a `dark` asked: Look 2's green-black, or
/// the person's look's glass colour (แผงควบคุม › ปรับแต่ง): near white in a light theme, so its glass
/// is light, not grey; the look's see-through (0 opaque) shading it further.
fn glass_shade(dark: f32) -> ([u32; 3], u32) {
    let dark = dark.clamp(0.0, 1.0);
    match phai_surface::look::palette() {
        Some(p) => {
            let k = dark + (1.0 - dark) * (1.0 - p.see.clamp(0.0, 1.0)) * 0.92;
            ([p.glass.r as u32, p.glass.g as u32, p.glass.b as u32], (k * 256.0) as u32)
        }
        None => ([0x06, 0x14, 0x0E], (dark * 256.0) as u32),
    }
}

/// The screen's pixels. `w`, `h` and `px` are the screen's own pixels; everything drawn is given in
/// logical units, `scale` physical pixels each (desktop/docs/scaling.md: 1, 1.25, 1.5, 2), and is
/// drawn at the physical size, never drawn small and enlarged (the owner, 2026-12-05: "font ต่างๆ
/// ชัดเจนที่สุด"). `clip` is logical too. At scale 1 the two are the same.
pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
    pub clip: Rect,
    pub scale: f32,
    /// Whether the pixels' alpha means anything: true in a program's buffer that is see-through
    /// (cleared, then drawn on; the display frosts what is behind it), false on the screen, where
    /// every pixel is opaque whatever its top byte says. The water drop reads it.
    pub see_through: bool,
    /// The clip before a painter's own (phai-surface's `Painter::clip`: a list's place), given
    /// back when that ends; None: no painter's clip in force.
    pub outer_clip: Option<Rect>,
    /// The part of the screen being drawn again, in physical pixels (phai-app's buffer: only what
    /// changed since the last frame); nothing is drawn outside it, whatever the clip. None: all.
    pub band: Option<Rect>,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas { w, h, px: vec![0; w * h], clip: Rect::new(0, 0, w as i32, h as i32), scale: 1.0, see_through: false, outer_clip: None, band: None }
    }

    /// A canvas of `w` x `h` physical pixels at `scale`; its clip the whole screen.
    pub fn scaled(w: usize, h: usize, scale: f32) -> Canvas {
        let mut c = Canvas::new(w, h);
        c.scale = scale;
        c.clip = c.logical();
        c
    }

    /// The whole screen in logical units.
    pub fn logical(&self) -> Rect {
        Rect::new(0, 0, (self.w as f32 / self.scale).round() as i32, (self.h as f32 / self.scale).round() as i32)
    }

    /// A logical rectangle in physical pixels: each edge rounded to the nearest pixel, so that
    /// rectangles side by side meet with neither a gap nor an overlap.
    pub fn phys(&self, r: Rect) -> Rect {
        if self.scale == 1.0 {
            return r;
        }
        let s = self.scale;
        let (x0, y0) = ((r.x as f32 * s).round() as i32, (r.y as f32 * s).round() as i32);
        let (x1, y1) = ((r.right() as f32 * s).round() as i32, (r.bottom() as f32 * s).round() as i32);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// A logical point in physical pixels.
    pub fn phys_at(&self, x: i32, y: i32) -> (i32, i32) {
        if self.scale == 1.0 {
            return (x, y);
        }
        ((x as f32 * self.scale).round() as i32, (y as f32 * self.scale).round() as i32)
    }

    /// The physical pixels that may be drawn.
    fn phys_clip(&self) -> Rect {
        let c = self.phys(self.clip).intersect(&self.full());
        match self.band {
            Some(b) => c.intersect(&b),
            None => c,
        }
    }

    pub fn full(&self) -> Rect {
        Rect::new(0, 0, self.w as i32, self.h as i32)
    }

    /// The part of `r` (logical) that may be drawn, in physical pixels.
    pub fn visible(&self, r: Rect) -> Rect {
        self.phys(r).intersect(&self.phys_clip())
    }

    /// The part of `r` (physical) that may be drawn.
    pub fn visible_px(&self, r: Rect) -> Rect {
        r.intersect(&self.phys_clip())
    }

    /// Copies the rows `band` (logical) of `from`, a canvas of the same size, whatever the clip.
    pub fn copy_band(&mut self, from: &Canvas, band: Rect) {
        if (from.w, from.h, from.px.len()) != (self.w, self.h, self.px.len()) {
            return;
        }
        let b = self.phys(band).intersect(&self.full());
        for y in b.y..b.bottom() {
            let a = y as usize * self.w + b.x as usize;
            self.px[a..a + b.w as usize].copy_from_slice(&from.px[a..a + b.w as usize]);
        }
    }

    /// Copies `src` (a picture of the same size) inside the clip.
    pub fn copy_from(&mut self, src: &[u32]) {
        let c = self.phys_clip();
        for y in c.y..c.bottom() {
            let a = y as usize * self.w + c.x as usize;
            self.px[a..a + c.w as usize].copy_from_slice(&src[a..a + c.w as usize]);
        }
    }

    pub fn fill(&mut self, r: Rect, color: u32) {
        let c = self.visible(r);
        // nothing at all: nothing to do; opaque: each row set at once (what `over` gives for every
        // pixel), a window's whole desk is millions of pixels each frame
        if color == 0 || c.w <= 0 || c.h <= 0 {
            return;
        }
        if color >> 24 == 255 {
            for y in c.y..c.bottom() {
                let a = y as usize * self.w + c.x as usize;
                self.px[a..a + c.w as usize].fill(color);
            }
            return;
        }
        for y in c.y..c.bottom() {
            for x in c.x..c.right() {
                let i = y as usize * self.w + x as usize;
                self.px[i] = over(self.px[i], color);
            }
        }
    }

    /// A rounded rectangle painted by `paint(x, y)` (premultiplied), its edge smoothed.
    pub fn round(&mut self, r: Rect, radius: f32, mut paint: impl FnMut(i32, i32, f32) -> u32) {
        let (c, rr, rad, sc, w) = (self.visible(r), self.phys(r), radius * self.scale, self.scale, self.w);
        let px = &mut self.px;
        round_px(c, rr, rad, sc, &mut paint, |x, y, col| {
            let i = y as usize * w + x as usize;
            px[i] = over(px[i], col);
        });
    }

    /// The colours [`Canvas::round`] would lay, each with its physical pixel, none laid: the same
    /// pixels asked of `paint` in the same order (phai-app's buffer tells by them what changed).
    pub fn round_colors(&self, r: Rect, radius: f32, mut paint: impl FnMut(i32, i32, f32) -> u32, put: impl FnMut(i32, i32, u32)) {
        round_px(self.visible(r), self.phys(r), radius * self.scale, self.scale, &mut paint, put);
    }

    /// The physical pixels of `r` made see-through (0), inside the clip: the window's ground when
    /// it is clear ([`Canvas::clear`] in physical pixels, so no edge is lost to rounding).
    pub fn clear_px(&mut self, r: Rect) {
        let c = self.visible_px(r);
        for y in c.y..c.bottom() {
            let row = y as usize * self.w;
            self.px[row + c.x as usize..row + c.right() as usize].fill(0);
        }
    }

    /// As [`Canvas::round`], the closure told each physical pixel's centre in logical units, not
    /// rounded (at 200 % two pixels of a unit differ): for shapes inside the shape, such as the
    /// liquid's waving edge. At scale 1 the centre is (x + 0.5, y + 0.5), as before.
    pub fn round_at(&mut self, r: Rect, radius: f32, mut paint: impl FnMut(f32, f32, f32) -> u32) {
        let c = self.visible(r);
        let sc = self.scale;
        let (r, radius) = (self.phys(r), radius * sc);
        let inner = radius.ceil() as i32 + 1;
        for y in c.y..c.bottom() {
            let near_y = y < r.y + inner || y >= r.bottom() - inner;
            for x in c.x..c.right() {
                let near = near_y || x < r.x + inner || x >= r.right() - inner;
                let (cov, d) = if near {
                    let d = round_rect_distance(&r, radius, x as f32 + 0.5, y as f32 + 0.5);
                    ((0.5 - d).clamp(0.0, 1.0), d)
                } else {
                    (1.0, -radius)
                };
                if cov <= 0.0 {
                    continue;
                }
                let col = paint((x as f32 + 0.5) / sc, (y as f32 + 0.5) / sc, d / sc);
                let i = y as usize * self.w + x as usize;
                self.px[i] = over(self.px[i], if cov < 1.0 { scale(col, cov) } else { col });
            }
        }
    }

    /// A soft shadow around a rounded rectangle, `spread` pixels wide, dropped by `dy`; nothing under
    /// the rectangle itself, full right to its edge all the same (the hole once dropped with the
    /// shadow: a lip of bare wallpaper below every window). Lighter on a light look, where the
    /// same black looks far heavier.
    pub fn shadow(&mut self, r: Rect, radius: f32, spread: f32, dy: i32, strength: f32) {
        let rr = self.phys(Rect::new(r.x, r.y + dy, r.w, r.h));
        let (radius, spread) = (radius * self.scale, spread * self.scale);
        let s = spread.ceil() as i32;
        let area = self.visible_px(rr.grow(s));
        let inner = radius as i32 + 2;
        // the box itself, under which nothing is drawn
        let own = self.phys(r);
        let strength = if phai_surface::look::palette().is_some_and(|p| p.light) { strength * 0.45 } else { strength };
        for y in area.y..area.bottom() {
            let mid = y >= own.y + inner && y < own.bottom() - inner;
            let mut x = area.x;
            while x < area.right() {
                if mid && x >= own.x + inner && x < own.right() - inner {
                    x = own.right() - inner;
                    continue;
                }
                let d = round_rect_distance(&rr, radius, x as f32 + 0.5, y as f32 + 0.5);
                if d < spread && round_rect_distance(&own, radius, x as f32 + 0.5, y as f32 + 0.5) > -2.0 {
                    let t = 1.0 - (d.max(0.0) / spread);
                    let a = (strength * t * t * 255.0) as u8;
                    let i = y as usize * self.w + x as usize;
                    self.px[i] = over(self.px[i], rgba(0, 4, 2, a));
                }
                x += 1;
            }
        }
    }

    /// A client's picture (premultiplied ARGB, `pw` wide): its part `src` drawn at (dx, dy), the
    /// lower corners rounded by `radius`.
    /// The picture keeps its own pixels: (dx, dy) is logical, the picture physical (a program's
    /// buffer drawn at the screen's scale, an icon drawn at its physical size).
    pub fn picture(&mut self, pic: &[u32], pw: usize, src: Rect, dx: i32, dy: i32, radius: f32) {
        let (dx, dy) = self.phys_at(dx, dy);
        let radius = radius * self.scale;
        let dst = Rect::new(dx, dy, src.w, src.h);
        let c = self.visible_px(dst);
        for y in c.y..c.bottom() {
            let sy = (y - dy + src.y) as usize;
            let corner_row = y >= dst.bottom() - radius as i32 - 1;
            if !corner_row && c.w > 0 {
                // a film or a browser over the whole screen comes this way: what is opaque is copied, sixteen at a time
                let from = sy * pw + (c.x - dx + src.x) as usize;
                let line = pic.get(from..).unwrap_or(&[]);
                let line = &line[..line.len().min(c.w as usize)];
                let at = y as usize * self.w + c.x as usize;
                let out = &mut self.px[at..at + line.len()];
                for (o, l) in out.chunks_mut(16).zip(line.chunks(16)) {
                    if l.iter().fold(u32::MAX, |a, v| a & v) >> 24 == 255 {
                        o.copy_from_slice(l);
                    } else {
                        for (d, &p) in o.iter_mut().zip(l) {
                            *d = over(*d, p);
                        }
                    }
                }
                continue;
            }
            for x in c.x..c.right() {
                let sx = (x - dx + src.x) as usize;
                let Some(&p) = pic.get(sy * pw + sx) else { continue };
                let mut p = p;
                if corner_row && (x < dst.x + radius as i32 + 1 || x >= dst.right() - radius as i32 - 1) {
                    let d = round_rect_distance(&Rect::new(dst.x, dst.y - 40, dst.w, dst.h + 40), radius, x as f32 + 0.5, y as f32 + 0.5);
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    p = scale(p, cov);
                }
                let i = y as usize * self.w + x as usize;
                self.px[i] = over(self.px[i], p);
            }
        }
    }

    /// A program's buffer, its part `src` (in the buffer's pixels) drawn into the logical
    /// rectangle `dst`, the lower corners rounded by `radius` (desktop/docs/scaling.md step 3): pixel
    /// for pixel when they are the same size on the screen (a 2x buffer at 200 %), each screen pixel
    /// the average of the buffer's under it when the buffer is larger (a 2x buffer at 125 or 150 %),
    /// the nearest when it is smaller (a 1x buffer at 200 %). At 125 % a place on the screen's pixels is one wider or
    /// narrower as it stands at an odd unit or an even one: a buffer one pixel off is still its own pixels, one for one.
    pub fn picture_into(&mut self, pic: &[u32], pw: usize, src: Rect, dst: Rect, radius: f32) {
        if src.w <= 0 || src.h <= 0 || dst.w <= 0 || dst.h <= 0 {
            return;
        }
        let d = self.phys(dst);
        if (d.w - src.w).abs() <= 1 && (d.h - src.h).abs() <= 1 && d.w > 0 && d.h > 0 {
            // the same size: the picture's own pixels, at the physical place
            let (sc, cl) = (self.scale, self.clip);
            let pc = self.phys(cl);
            self.scale = 1.0;
            self.clip = pc;
            let (w, h, r) = (src.w.min(d.w), src.h.min(d.h), radius * sc);
            self.picture(pic, pw, Rect::new(src.x, src.y, w, h), d.x, d.y, r);
            // a pixel short: its last column or row once more, but for the rounded corners
            let round = r.ceil() as i32;
            if d.w > w {
                self.picture(pic, pw, Rect::new(src.x + w - 1, src.y, 1, h - round), d.x + w, d.y, 0.0);
            }
            if d.h > h {
                self.picture(pic, pw, Rect::new(src.x + round, src.y + h - 1, w - 2 * round, 1), d.x + round, d.y + h, 0.0);
            }
            self.scale = sc;
            self.clip = cl;
            return;
        }
        if d.w > src.w || d.h > src.h {
            return self.picture_near(pic, pw, src, d, radius);
        }
        // larger: each screen pixel the mean of the buffer's pixels it covers (premultiplied)
        let c = self.visible_px(d);
        let radius = radius * self.scale;
        let (kx, ky) = (src.w as f32 / d.w as f32, src.h as f32 / d.h as f32);
        for y in c.y..c.bottom() {
            let y0 = src.y as f32 + (y - d.y) as f32 * ky;
            let (sy0, sy1) = (y0 as usize, ((y0 + ky).ceil() as usize).min((src.y + src.h) as usize).max(y0 as usize + 1));
            let corner_row = y >= d.bottom() - radius as i32 - 1;
            for x in c.x..c.right() {
                let x0 = src.x as f32 + (x - d.x) as f32 * kx;
                let (sx0, sx1) = (x0 as usize, ((x0 + kx).ceil() as usize).min((src.x + src.w) as usize).max(x0 as usize + 1));
                let (mut a, mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        let Some(&p) = pic.get(sy * pw + sx) else { continue };
                        a += p >> 24;
                        r += (p >> 16) & 0xFF;
                        g += (p >> 8) & 0xFF;
                        b += p & 0xFF;
                        n += 1;
                    }
                }
                if n == 0 {
                    continue;
                }
                let mut p = (a / n) << 24 | (r / n) << 16 | (g / n) << 8 | (b / n);
                if corner_row && (x < d.x + radius as i32 + 1 || x >= d.right() - radius as i32 - 1) {
                    let dd = round_rect_distance(&Rect::new(d.x, d.y - 40, d.w, d.h + 40), radius, x as f32 + 0.5, y as f32 + 0.5);
                    let cov = (0.5 - dd).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    p = scale(p, cov);
                }
                let i = y as usize * self.w + x as usize;
                self.px[i] = over(self.px[i], p);
            }
        }
    }

    /// A program's picture made for scale 1 (it has not been told the screen's scale): its part
    /// `src` fills the logical rectangle of that size at (dx, dy), each physical pixel from the
    /// nearest of the picture's, the lower corners rounded by `radius`. At scale 1 it is
    /// [`Canvas::picture`].
    pub fn picture_logical(&mut self, pic: &[u32], pw: usize, src: Rect, dx: i32, dy: i32, radius: f32) {
        if self.scale == 1.0 {
            return self.picture(pic, pw, src, dx, dy, radius);
        }
        self.picture_near(pic, pw, src, self.phys(Rect::new(dx, dy, src.w, src.h)), radius);
    }

    /// `src` of a picture over `dst`, in the screen's own pixels, each from the nearest of the picture's.
    fn picture_near(&mut self, pic: &[u32], pw: usize, src: Rect, dst: Rect, radius: f32) {
        let c = self.visible_px(dst);
        let radius = radius * self.scale;
        if dst.w <= 0 || dst.h <= 0 {
            return;
        }
        for y in c.y..c.bottom() {
            let sy = src.y as usize + ((y - dst.y) as usize * src.h as usize / dst.h as usize).min(src.h as usize - 1);
            let corner_row = y >= dst.bottom() - radius as i32 - 1;
            for x in c.x..c.right() {
                let sx = src.x as usize + ((x - dst.x) as usize * src.w as usize / dst.w as usize).min(src.w as usize - 1);
                let Some(&p) = pic.get(sy * pw + sx) else { continue };
                let mut p = p;
                if corner_row && (x < dst.x + radius as i32 + 1 || x >= dst.right() - radius as i32 - 1) {
                    let d = round_rect_distance(&Rect::new(dst.x, dst.y - 40, dst.w, dst.h + 40), radius, x as f32 + 0.5, y as f32 + 0.5);
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    p = scale(p, cov);
                }
                let i = y as usize * self.w + x as usize;
                self.px[i] = over(self.px[i], p);
            }
        }
    }

    /// A picture drawn scaled into `dst` (each pixel from the nearest of the picture's) at
    /// `alpha`: a window flying to the dock or fading as it closes.
    /// `r` made see-through (every pixel 0: nothing, no alpha), for what the graphics card draws
    /// under the canvas there (a browser's page).
    pub fn clear(&mut self, r: Rect) {
        let c = self.visible(r);
        for y in c.y..c.bottom() {
            let row = y as usize * self.w;
            self.px[row + c.x as usize..row + c.right() as usize].fill(0);
        }
    }

    /// Straight-alpha RGBA bytes (as a web page's pixels come) drawn at their own size with their
    /// top left at (x, y): an opaque pixel copied as it is, the others blended. A page is opaque,
    /// so this is a copy, row by row, with no buffer made on the way (a frame of a browser).
    pub fn rgba_at(&mut self, rgba: &[u8], w: usize, h: usize, x: i32, y: i32) {
        if rgba.len() < w * h * 4 {
            return;
        }
        let (x, y) = self.phys_at(x, y);
        let c = self.visible_px(Rect::new(x, y, w as i32, h as i32));
        for yy in c.y..c.bottom() {
            let src = (yy - y) as usize * w;
            let dst = yy as usize * self.w;
            for xx in c.x..c.right() {
                let s = (src + (xx - x) as usize) * 4;
                let p = &rgba[s..s + 4];
                let i = dst + xx as usize;
                match p[3] {
                    255 => self.px[i] = 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32,
                    0 => {}
                    a => {
                        let a = a as u32;
                        let m = |c: u8| (c as u32 * a + 127) / 255;
                        self.px[i] = over(self.px[i], a << 24 | m(p[0]) << 16 | m(p[1]) << 8 | m(p[2]));
                    }
                }
            }
        }
    }

    pub fn picture_scaled(&mut self, pic: &[u32], pw: usize, ph: usize, dst: Rect, alpha: f32) {
        if dst.w <= 0 || dst.h <= 0 || pw == 0 || ph == 0 || alpha <= 0.0 {
            return;
        }
        let c = self.visible(dst);
        let dst = self.phys(dst);
        let a = alpha.min(1.0);
        if dst.w as usize == pw && dst.h as usize == ph && pic.len() >= pw * ph {
            // at its own size (a window fading where it stands): row by row, no sampling
            let k = (a.clamp(0.0, 1.0) * 256.0) as u32;
            for y in c.y..c.bottom() {
                let s0 = (y - dst.y) as usize * pw + (c.x - dst.x) as usize;
                let d0 = y as usize * self.w + c.x as usize;
                let n = c.w as usize;
                for (d, &p) in self.px[d0..d0 + n].iter_mut().zip(&pic[s0..s0 + n]) {
                    let p = if k >= 256 { p } else { ((p >> 8 & 0x00FF_00FF) * k & 0xFF00_FF00) | ((p & 0x00FF_00FF) * k >> 8 & 0x00FF_00FF) };
                    *d = over(*d, p);
                }
            }
            return;
        }
        for y in c.y..c.bottom() {
            let sy = (((y - dst.y) as usize * ph) / dst.h as usize).min(ph - 1);
            for x in c.x..c.right() {
                let sx = (((x - dst.x) as usize * pw) / dst.w as usize).min(pw - 1);
                let Some(&p) = pic.get(sy * pw + sx) else { continue };
                let i = y as usize * self.w + x as usize;
                self.px[i] = over(self.px[i], if a < 1.0 { scale(p, a) } else { p });
            }
        }
    }

    /// A window on its way to another size, drawn at `dst`: nothing in it is made larger or smaller (the owner, 2027-01-01, of a
    /// picture that was stretched: "มันจะใหญ่ แล้วปรับเข้า size ปกติ"). Its upper left stays at the frame's upper left, its edges and
    /// corners (`edge`) at the frame's edges, its title in the middle and its lights at the right (`title`, the bar's height and
    /// the room the lights take); what the picture has not yet is its last column and its ground ([`ground`]) again.
    pub fn picture_fitted(&mut self, pic: Pic<'_>, dst: Rect, edge: f32, title: Option<(f32, f32)>, alpha: f32) {
        let (px, pw, ph) = pic;
        if dst.w <= 0 || dst.h <= 0 || alpha <= 0.0 || pw == 0 || ph == 0 || px.len() < pw * ph {
            return;
        }
        let c = self.visible(dst);
        let (dst, s) = (self.phys(dst), self.scale);
        let (dw, dh) = (dst.w as usize, dst.h as usize);
        let edge = ((edge * s).ceil() as usize).min(dw / 2).min(dh / 2).min(pw / 2).min(ph / 2).max(1);
        let title = title.map(|(h, lights)| ((h * s) as usize, (lights * s) as usize, (150.0 * s) as usize));
        let a = (alpha.min(1.0) * 256.0) as u32;
        // its last row above its lower edge, and that row's ground where the frame is taller than the picture
        let last = ph.saturating_sub(edge + 1);
        let below = if dh > ph { ground(&px[last * pw..(last + 1) * pw], (160.0 * s) as usize) } else { Vec::new() };
        let mut row = vec![0u32; dw];
        let mut low: Vec<u32>;
        for y in c.y..c.bottom() {
            let dy = (y - dst.y) as usize;
            let from = if dy + edge >= dh {
                let sy = ph - (dh - dy).min(ph);
                let at = &px[sy * pw..(sy + 1) * pw];
                if dh > ph {
                    // the lower edge away from where it was: a button it cut through is not there a second time
                    low = ground(at, (160.0 * s) as usize);
                    low[..edge].copy_from_slice(&at[..edge]);
                    low[pw - edge..].copy_from_slice(&at[pw - edge..]);
                    &low[..]
                } else {
                    at
                }
            } else if dy > last {
                &below[..]
            } else {
                &px[dy * pw..(dy + 1) * pw]
            };
            fit_row(&mut row, from, edge, title.filter(|t| dy < t.0));
            let (x0, n) = ((c.x - dst.x) as usize, c.w as usize);
            let d0 = y as usize * self.w + c.x as usize;
            let to = &mut self.px[d0..d0 + n];
            // the corners are clear: laid over; the rows between have none
            if a >= 256 && (edge..dh.saturating_sub(edge)).contains(&dy) {
                to.copy_from_slice(&row[x0..x0 + n]);
            } else {
                for (d, &p) in to.iter_mut().zip(&row[x0..x0 + n]) {
                    *d = over(*d, if a >= 256 { p } else { part(p, a) });
                }
            }
        }
    }

    /// macOS's genie: the window's picture poured between `from` (the window) and `to` (its dock
    /// tile, below), `t` from 0 (the window as it is) to 1 (gone into the tile). The sides bend
    /// toward the tile, more the lower they are, and before they are all bent the picture is already
    /// sliding down the funnel, faster and faster: one move with no stop in the middle. A picture
    /// squeezed smaller is averaged, not picked from, and its slanting sides are smooth.
    pub fn genie(&mut self, pic: &[u32], pw: usize, ph: usize, from: Rect, to: Rect, t: f32) {
        let t = t.clamp(0.0, 1.0);
        if pw == 0 || ph == 0 || pic.len() < pw * ph || t >= 1.0 {
            return;
        }
        let (from, to) = (self.phys(from), self.phys(to));
        // a tile above the window (a desktop icon, a menu row): the same pour, upward
        let up = to.y + to.h / 2 < from.y + from.h / 2;
        let smooth = |x: f32| x * x * (3.0 - 2.0 * x);
        let (a, b) = pour(t);
        let total = if up { from.bottom() - to.y } else { to.bottom() - from.y }.max(1) as f32;
        let hf = (from.h as f32 / total).min(1.0);
        // its lower end goes ahead while the sides bend, down to the tile as a neck, and runs out there;
        // the rest is drawn after it
        let (top, bot) = (b, hf + a * (1.0 - hf) + b * 0.35);
        if bot - top <= 0.0005 {
            return;
        }
        let alpha = if t > 0.9 { (1.0 - t) / 0.1 } else { 1.0 };
        let (y0, y1) = if up { (to.y, from.bottom()) } else { (from.y, to.bottom()) };
        let area = Rect::new(from.x.min(to.x), y0, from.right().max(to.right()) - from.x.min(to.x), y1 - y0);
        let c = self.visible_px(area);
        // how many rows of the picture one row of the screen holds
        let tall = ph as f32 / ((bot - top) * total);
        let w = self.w;
        let row_at = |y: i32, line: &mut [u32]| {
            // p runs from the window's far edge toward the tile, at the middle of the row
            let p = if up { (from.bottom() - y) as f32 - 0.5 } else { (y - from.y) as f32 + 0.5 } / total;
            let mut v = (p - top) / (bot - top);
            if !(0.0..1.0).contains(&v) {
                return;
            }
            if up {
                v = 1.0 - v;
            }
            let f = a * smooth(p.min(1.0));
            let l = from.x as f32 + (to.x - from.x) as f32 * f;
            let r = from.right() as f32 + (to.right() - from.right()) as f32 * f;
            if r - l < 1.0 {
                return;
            }
            let wide = pw as f32 / (r - l);
            // samples each way: one where the picture is at its own size or larger, more where it is squeezed
            let n = |k: f32| if k <= 1.02 { 1 } else { (k.ceil() as usize).clamp(2, 4) };
            let (nx, ny) = (n(wide), n(tall));
            let mut rows = [0usize; 4];
            for (k, row) in rows.iter_mut().enumerate().take(ny) {
                let at = v * ph as f32 + tall * ((k as f32 + 0.5) / ny as f32 - 0.5);
                *row = (at.max(0.0) as usize).min(ph - 1) * pw;
            }
            let (x0, x1) = ((l.floor() as i32).max(c.x), (r.ceil() as i32).min(c.right()));
            if x0 >= x1 {
                return;
            }
            // where in a row of the picture the pixel at x0 starts, and the step to the next, in 1/65536
            const ONE: f32 = 65536.0;
            let step = (wide * ONE) as i64;
            let mut u = ((x0 as f32 - l) * wide * ONE) as i64;
            let last = pw as i64 - 1;
            let mut at = [0i64; 4];
            for (k, a) in at.iter_mut().enumerate().take(nx) {
                *a = (wide * (k as f32 + 0.5) / nx as f32 * ONE) as i64;
            }
            // the pixels the picture covers whole: all but those of its two slanting sides
            let (in0, in1) = (l.ceil() as i32, r.floor() as i32);
            let m = (nx * ny) as u32;
            for (x, d) in (x0..x1).zip(&mut line[x0 as usize..x1 as usize]) {
                let px = if m == 1 {
                    pic[rows[0] + ((u + at[0]) >> 16).clamp(0, last) as usize]
                } else {
                    // sixteen samples of 255 at most: each colour has sixteen bits to add up in
                    let (mut rb, mut ag) = (0u32, 0u32);
                    for a in &at[..nx] {
                        let sx = ((u + a) >> 16).clamp(0, last) as usize;
                        for row in &rows[..ny] {
                            let q = pic[row + sx];
                            rb += q & 0x00FF_00FF;
                            ag += q >> 8 & 0x00FF_00FF;
                        }
                    }
                    if m == 4 {
                        (ag << 6 & 0xFF00_FF00) | (rb >> 2 & 0x00FF_00FF)
                    } else {
                        ((ag >> 16) / m) << 24 | ((rb >> 16) / m) << 16 | ((ag & 0xFFFF) / m) << 8 | (rb & 0xFFFF) / m
                    }
                };
                u += step;
                if px >> 24 == 0 {
                    continue;
                }
                let k = if x >= in0 && x < in1 { alpha } else { alpha * (((x + 1) as f32).min(r) - (x as f32).max(l)).clamp(0.0, 1.0) };
                *d = over(*d, if k < 1.0 { scale(px, k) } else { px });
            }
        };
        if c.is_empty() {
            return;
        }
        // a big window on a fine screen is a million points a step: the rows are shared among a few cores
        let cores = if c.w as usize * c.h as usize > 200_000 { std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4) } else { 1 };
        let lines = &mut self.px[c.y as usize * w..c.bottom() as usize * w];
        if cores == 1 {
            for (y, line) in (c.y..).zip(lines.chunks_exact_mut(w)) {
                row_at(y, line);
            }
            return;
        }
        // small shares taken in turn: the rows near the tile are short, those above are long
        let share = (c.h as usize).div_ceil(cores * 8);
        let work = std::sync::Mutex::new((c.y..).step_by(share).zip(lines.chunks_mut(share * w)));
        let paint = || loop {
            let Some((y0, part)) = work.lock().unwrap_or_else(|e| e.into_inner()).next() else { return };
            for (y, line) in (y0..).zip(part.chunks_exact_mut(w)) {
                row_at(y, line);
            }
        };
        std::thread::scope(|s| {
            for _ in 1..cores {
                // no thread to be had: the others do its share
                let _ = std::thread::Builder::new().spawn_scoped(s, paint);
            }
            paint();
        });
    }

    /// What of `r` stands on the screen, in logical units: the place [`Canvas::snapshot`]'s picture of it is of.
    pub fn shown(&self, r: Rect) -> Rect {
        r.intersect(&self.logical())
    }

    /// The pixels of `r` as they are now, the corners outside a rounded rect of `radius` made
    /// clear: a window's picture, taken from the screen, for its animation.
    pub fn snapshot(&self, r: Rect, radius: f32) -> (Vec<u32>, usize, usize) {
        let (r, radius) = (self.phys(r), radius * self.scale);
        let c = self.full().intersect(&r);
        let (w, h) = (c.w.max(0) as usize, c.h.max(0) as usize);
        let mut out = vec![0u32; w * h];
        for y in 0..h {
            for x in 0..w {
                let (gx, gy) = (c.x + x as i32, c.y + y as i32);
                let d = round_rect_distance(&r, radius, gx as f32 + 0.5, gy as f32 + 0.5);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let p = self.px[gy as usize * self.w + gx as usize] | 0xff00_0000;
                    out[y * w + x] = if cov < 1.0 { scale(p, cov) } else { p };
                }
            }
        }
        (out, w, h)
    }

    /// A drop of water on the screen (as a phone's clear glass): what is below seen through it, not
    /// blurred, bent toward the middle near its rim as a lens bends it and a little enlarged, `tint`
    /// laid over it by `tint_a` (0..1), a bright thin rim where the light comes from (upper left)
    /// and a fainter one opposite.
    pub fn water(&mut self, r: Rect, radius: f32, tint: (u8, u8, u8), tint_a: f32) {
        let sc = self.scale;
        let rr = self.phys(r);
        let rad = (radius * sc).min(rr.w as f32 / 2.0).min(rr.h as f32 / 2.0);
        let area = self.visible_px(rr);
        if area.is_empty() {
            return;
        }
        // what is below, before the drop is drawn, to bend from
        let band = (rr.h as f32 / 2.0).min(16.0 * sc).max(1.0);
        let from = self.visible_px(rr.grow(band.ceil() as i32 + 2));
        let (fw, fh) = (from.w as usize, from.h as usize);
        let mut below = vec![0u32; fw * fh];
        for y in 0..fh {
            let row = (from.y as usize + y) * self.w + from.x as usize;
            below[y * fw..y * fw + fw].copy_from_slice(&self.px[row..row + fw]);
        }
        let get = |x: f32, y: f32| -> (f32, f32, f32, f32) {
            let x = (x - from.x as f32 - 0.5).clamp(0.0, fw as f32 - 1.001);
            let y = (y - from.y as f32 - 0.5).clamp(0.0, fh as f32 - 1.001);
            let (x0, y0) = (x as usize, y as usize);
            let (ax, ay) = (x - x0 as f32, y - y0 as f32);
            let ch = |p: u32, s: u32| ((p >> s) & 0xFF) as f32;
            let px = |xx: usize, yy: usize| below[yy * fw + xx];
            let (a, b, c, d) = (px(x0, y0), px(x0 + 1, y0), px(x0, y0 + 1), px(x0 + 1, y0 + 1));
            let m = |s: u32| {
                let top = ch(a, s) + (ch(b, s) - ch(a, s)) * ax;
                let bot = ch(c, s) + (ch(d, s) - ch(c, s)) * ax;
                top + (bot - top) * ay
            };
            (m(16), m(8), m(0), m(24))
        };
        let (cx, cy) = (rr.x as f32 + rr.w as f32 / 2.0, rr.y as f32 + rr.h as f32 / 2.0);
        let (lx, ly) = (-0.55f32, -0.83f32);
        let mut out = Vec::with_capacity((area.w * area.h) as usize);
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = round_rect_distance(&rr, rad, px, py);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    out.push(None);
                    continue;
                }
                // the rim's outward direction
                let gx = round_rect_distance(&rr, rad, px + 0.5, py) - round_rect_distance(&rr, rad, px - 0.5, py);
                let gy = round_rect_distance(&rr, rad, px, py + 0.5) - round_rect_distance(&rr, rad, px, py - 0.5);
                let gl = (gx * gx + gy * gy).sqrt().max(1e-4);
                let (nx, ny) = (gx / gl, gy / gl);
                // 0 at the rim, 1 a band's width in
                let t = (-d / band).clamp(0.0, 1.0);
                let bend = band * 0.7 * (1.0 - t) * (1.0 - t);
                let (sx, sy) = (cx + (px - nx * bend - cx) * 0.93, cy + (py - ny * bend - cy) * 0.93);
                // what is below, premultiplied with its alpha: on a screen (opaque) alpha is 255 and
                // all of this is as it always was; in a see-through window (a program's buffer
                // cleared) each step is a layer drawn "over" it, so the drop stays see-through
                let (mut r0, mut g0, mut b0, a_below) = get(sx, sy);
                let mut a0 = if self.see_through { a_below } else { 255.0 };
                // a little lighter than what is below (white at 6 % over it), then the tint
                r0 += (255.0 - r0) * 0.06;
                g0 += (255.0 - g0) * 0.06;
                b0 += (255.0 - b0) * 0.06;
                a0 += (255.0 - a0) * 0.06;
                r0 += (tint.0 as f32 - r0) * tint_a;
                g0 += (tint.1 as f32 - g0) * tint_a;
                b0 += (tint.2 as f32 - b0) * tint_a;
                a0 += (255.0 - a0) * tint_a;
                // the light on the rim: a thin bright line where it faces the light, fainter opposite,
                // and a soft glow just inside
                let facing = nx * lx + ny * ly;
                let rim = (1.0 - (-d) / (1.4 * sc)).clamp(0.0, 1.0);
                let glow = (1.0 - (-d) / (5.0 * sc)).clamp(0.0, 1.0);
                let lit = rim * (0.18 + 0.72 * facing.max(0.0) + 0.38 * (-facing).max(0.0))
                    + glow * glow * 0.12 * facing.max(0.0);
                let lit = lit.clamp(0.0, 1.0);
                r0 += (255.0 - r0) * lit;
                g0 += (255.0 - g0) * lit;
                b0 += (255.0 - b0) * lit;
                a0 += (255.0 - a0) * lit;
                // premultiplied: no channel above the alpha
                let a = a0.clamp(0.0, 255.0);
                let col = (a.round() as u32) << 24 | (r0.clamp(0.0, a) as u32) << 16 | (g0.clamp(0.0, a) as u32) << 8 | b0.clamp(0.0, a) as u32;
                out.push(Some(if cov < 1.0 { scale(col, cov) } else { col }));
            }
        }
        let mut k = 0;
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(col) = out[k] {
                    let i = y as usize * self.w + x as usize;
                    self.px[i] = over(self.px[i], col);
                }
                k += 1;
            }
        }
    }

    /// The water-drop glass: what is below seen through frost (`frosted`, the blurred wallpaper),
    /// darkened toward green-black (the person's look's glass), lit along the upper rim, `glow` of emerald (their accent) inside. A window that
    /// made no bamboo (a solid ground: Windows) gives none: what is on the canvas under it is seen,
    /// here and in [`Canvas::frost`] and [`Canvas::frost_round`] (never a read past the end).
    pub fn glass(&mut self, r: Rect, radius: f32, frosted: &[u32], dark: f32, glow: f32) {
        let w = self.w;
        let c = self.visible(r);
        let sc = self.scale;
        let (r, radius) = (self.phys(r), radius * sc);
        let top = r.y as f32;
        let hgt = r.h.max(1) as f32;
        let inner = radius.ceil() as i32 + 2;
        let (dark_rgb, dk) = glass_shade(dark);
        // the light inside: Look 2's emerald, or the person's accent at the same strength
        // its rim's light: Look 2's mint, or the look's (phai_surface::look::rim)
        let rim_rgb = {
            let c = phai_surface::look::rim(255);
            if phai_surface::look::palette().is_some() { [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32] } else { [140.0, 255.0, 190.0] }
        };
        let light_in = phai_surface::look::palette().map_or([30.0, 160.0, 95.0], |p| [p.accent.r as f32 * 0.76, p.accent.g as f32 * 0.76, p.accent.b as f32 * 0.76]);
        for y in c.y..c.bottom() {
            let t = (y as f32 + 0.5 - top) / hgt;
            // the light from above: brighter in the top third
            let sheen = (1.0 - t / 0.45).max(0.0).powi(2) * 0.10;
            // the glow from below, like light through a green drop
            let g = (t - 0.35).max(0.0) / 0.65 * glow;
            let near_y = y < r.y + inner || y >= r.bottom() - inner;
            // the same for every pixel of this row, in whole numbers
            let lift = [(sheen * 255.0 + g * light_in[0]) as u32, (sheen * 255.0 + g * light_in[1]) as u32, (sheen * 255.0 + g * light_in[2]) as u32];
            let row = y as usize * w;
            for x in c.x..c.right() {
                let i = row + x as usize;
                let near = near_y || x < r.x + inner || x >= r.right() - inner;
                let d = if near { round_rect_distance(&r, radius, x as f32 + 0.5, y as f32 + 0.5) } else { -radius };
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let f = frosted.get(i).copied().unwrap_or(self.px[i]);
                let mut col = 0u32;
                for (k, sh) in [16u32, 8, 0].into_iter().enumerate() {
                    let below = (f >> sh) & 0xFF;
                    let v = (below * (256 - dk) + dark_rgb[k] * dk) >> 8;
                    col |= (v + lift[k]).min(255) << sh;
                }
                if near {
                    let add = |c: u32, r: f32, g: f32, b: f32| -> u32 {
                        let ch = |s: u32, v: f32| ((((c >> s) & 0xFF) as f32 + v).min(255.0) as u32) << s;
                        ch(16, r) | ch(8, g) | ch(0, b)
                    };
                    // the rim: a bright line at the top edge, a soft one at the sides, dark below
                    // the rim's width in logical units, so it is as wide at every scale
                    let d = if sc == 1.0 { d } else { d / sc };
                    if d > -1.6 {
                        let k = (1.0 - (d + 1.6) / 1.6).clamp(0.0, 1.0);
                        let rim = if t < 0.5 { 0.55 - t * 0.7 } else { 0.12 };
                        col = add(col, rim_rgb[0] * rim * (1.0 - k), rim_rgb[1] * rim * (1.0 - k), rim_rgb[2] * rim * (1.0 - k));
                    }
                    if d > -3.0 && t > 0.85 {
                        col = mix(col, 0xFF00_0000, 0.25);
                    }
                }
                // glass is opaque where it covers
                let col = col | 0xFF00_0000;
                self.px[i] = if cov < 1.0 { mix(self.px[i], col, cov) } else { col };
            }
        }
    }

    /// Frosted glass with no rim and no sheen: what is below seen through frost, darkened by `dark`,
    /// one even shade (a menu hanging from the menu bar and its place on the bar as one sheet, its
    /// edges drawn as the bar's line; the owner, 2026-12-06: "มันเหมือนกันตรงไหน?").
    pub fn frost(&mut self, r: Rect, frosted: &[u32], dark: f32) {
        let c = self.visible(r);
        let w = self.w;
        let (dark_rgb, dk) = glass_shade(dark);
        for y in c.y..c.bottom() {
            for x in c.x..c.right() {
                let i = y as usize * w + x as usize;
                let f = frosted.get(i).copied().unwrap_or(self.px[i]);
                let mut col = 0xFF00_0000u32;
                for (k, sh) in [16u32, 8, 0].into_iter().enumerate() {
                    let below = (f >> sh) & 0xFF;
                    col |= ((below * (256 - dk) + dark_rgb[k] * dk) >> 8) << sh;
                }
                self.px[i] = col;
            }
        }
    }

    /// [`Canvas::frost`] inside a rounded rectangle (Look 2's windows and panels): one even shade,
    /// its corners smooth.
    pub fn frost_round(&mut self, r: Rect, radius: f32, frosted: &[u32], dark: f32) {
        let c = self.visible(r);
        let (pr, rad) = (self.phys(r), radius * self.scale);
        let inner = rad.ceil() as i32 + 1;
        let w = self.w;
        let (dark_rgb, dk) = glass_shade(dark);
        for y in c.y..c.bottom() {
            for x in c.x..c.right() {
                let near = y < pr.y + inner || y >= pr.bottom() - inner || x < pr.x + inner || x >= pr.right() - inner;
                let cov = if near { (0.5 - round_rect_distance(&pr, rad, x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0) } else { 1.0 };
                if cov <= 0.0 {
                    continue;
                }
                let i = y as usize * w + x as usize;
                let p = self.px[i];
                let f = frosted.get(i).copied().unwrap_or(p);
                let mut col = 0xFF00_0000u32;
                for (k, sh) in [16u32, 8, 0].into_iter().enumerate() {
                    let below = (f >> sh) & 0xFF;
                    col |= ((below * (256 - dk) + dark_rgb[k] * dk) >> 8) << sh;
                }
                self.px[i] = if cov < 1.0 { mix(p, col, cov) } else { col };
            }
        }
    }

    /// An alpha mask (icon) in `color` with its top left at the logical point (x, y), at its own
    /// (physical) size.
    pub fn mask(&mut self, alpha: &[u8], mw: usize, mh: usize, x: i32, y: i32, color: (u8, u8, u8)) {
        let (x, y) = self.phys_at(x, y);
        self.mask_px(alpha, mw, mh, x, y, color);
    }

    /// The same, at the physical pixel (x, y) (a glyph placed by its physical offsets).
    pub fn mask_px(&mut self, alpha: &[u8], mw: usize, mh: usize, x: i32, y: i32, color: (u8, u8, u8)) {
        let c = self.visible_px(Rect::new(x, y, mw as i32, mh as i32));
        for py in c.y..c.bottom() {
            for px in c.x..c.right() {
                let a = alpha[(py - y) as usize * mw + (px - x) as usize];
                if a != 0 {
                    let i = py as usize * self.w + px as usize;
                    self.px[i] = over(self.px[i], rgba(color.0, color.1, color.2, a));
                }
            }
        }
    }

    /// Text with its baseline at (x, y); the width drawn.
    /// Drawn at `size x scale` (its glyphs at the physical size); the width is logical.
    pub fn text(&mut self, fonts: &[&Font], cache: &mut Cache, s: &str, size: f32, x: i32, y: i32, color: (u8, u8, u8)) -> f32 {
        let (w, h, clip, sc) = (self.w as i32, self.h as i32, self.phys_clip(), self.scale);
        let (x, y) = self.phys_at(x, y);
        let px = &mut self.px;
        draw(fonts, cache, s, size * sc, x, y, |gx, gy, cov| {
            if gx >= 0 && gy >= 0 && gx < w && gy < h && clip.contains(gx, gy) {
                let i = gy as usize * w as usize + gx as usize;
                px[i] = over(px[i], rgba(color.0, color.1, color.2, cov));
            }
        }) / sc
    }
}

/// A box blur run three times (close to a Gaussian), each way, of a whole picture.
pub fn blur(px: &[u32], w: usize, h: usize, radius: usize) -> Vec<u32> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    blur_on(px, w, h, radius, cores)
}

/// [`blur`] on `cores` threads: the rows' passes in bands of rows, the columns' in stripes of
/// columns (each worked in its own buffer, then laid back), the same pixels as on one.
pub fn blur_on(px: &[u32], w: usize, h: usize, radius: usize, cores: usize) -> Vec<u32> {
    if px.len() < w * h || w == 0 || h == 0 {
        return px.to_vec();
    }
    let cores = cores.clamp(1, 8);
    let mut a = px[..w * h].to_vec();
    let mut b = vec![0u32; w * h];
    if cores == 1 || w * h < 128 * 128 {
        for _ in 0..3 {
            pass(&a, &mut b, w, h, radius, true);
            pass(&b, &mut a, w, h, radius, false);
        }
        return a;
    }
    let rows = h.div_ceil(cores);
    let cols = w.div_ceil(cores);
    for _ in 0..3 {
        // across: each band of rows on its own core
        std::thread::scope(|sc| {
            for (i, out) in b.chunks_mut(rows * w).enumerate() {
                let src = &a[i * rows * w..i * rows * w + out.len()];
                sc.spawn(move || pass(src, out, w, out.len() / w, radius, true));
            }
        });
        // down: each stripe of columns on its own core, into its own buffer
        let stripes: Vec<(usize, Vec<u32>)> = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..w)
                .step_by(cols)
                .map(|x0| {
                    let src = &b;
                    sc.spawn(move || {
                        let sw = cols.min(w - x0);
                        let mut part = vec![0u32; sw * h];
                        for y in 0..h {
                            part[y * sw..(y + 1) * sw].copy_from_slice(&src[y * w + x0..y * w + x0 + sw]);
                        }
                        let mut done = vec![0u32; sw * h];
                        pass(&part, &mut done, sw, h, radius, false);
                        (x0, done)
                    })
                })
                .collect();
            hs.into_iter().map(|j| j.join().expect("a blur stripe")).collect()
        });
        for (x0, done) in stripes {
            let sw = done.len() / h;
            for y in 0..h {
                a[y * w + x0..y * w + x0 + sw].copy_from_slice(&done[y * sw..(y + 1) * sw]);
            }
        }
    }
    a
}

fn pass(src: &[u32], dst: &mut [u32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (n, lines) = if horizontal { (w, h) } else { (h, w) };
    let at = |line: usize, k: usize| if horizontal { line * w + k } else { k * w + line };
    let div = (2 * r + 1) as u32;
    for line in 0..lines {
        let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
        let get = |k: isize| src[at(line, k.clamp(0, n as isize - 1) as usize)];
        for k in -(r as isize)..=(r as isize) {
            let p = get(k);
            sr += (p >> 16) & 0xFF;
            sg += (p >> 8) & 0xFF;
            sb += p & 0xFF;
        }
        for k in 0..n {
            dst[at(line, k)] = (sr / div) << 16 | (sg / div) << 8 | (sb / div);
            let (add, sub) = (get(k as isize + r as isize + 1), get(k as isize - r as isize));
            sr = sr + ((add >> 16) & 0xFF) - ((sub >> 16) & 0xFF);
            sg = sg + ((add >> 8) & 0xFF) - ((sub >> 8) & 0xFF);
            sb = sb + (add & 0xFF) - (sub & 0xFF);
        }
    }
}

#[cfg(test)]
mod blur_on_cores_tests {
    /// The blur on several cores gives the very pixels it gives on one, at odd sizes too (rows and
    /// columns not shared out evenly, stripes narrower than the radius).
    /// A window's shadow lies right against its lower edge: no lip of bare wallpaper between them
    /// (the hole was dropped with the shadow), and nothing is drawn under the window itself.
    #[test]
    fn a_shadow_meets_the_box_it_is_under() {
        use super::{rgba, Canvas, Rect};
        let mut c = Canvas::new(200, 200);
        c.fill(Rect::new(0, 0, 200, 200), rgba(255, 255, 255, 255));
        c.shadow(Rect::new(50, 50, 100, 80), 12.0, 22.0, 8, 0.55);
        let at = |x: usize, y: usize| c.px[y * 200 + x] & 0xff;
        assert_eq!(at(100, 90), 255, "under the box");
        for y in 130..140 {
            assert!(at(100, y) < 200, "{y}: {}", at(100, y));
        }
        assert!(at(100, 159) > at(100, 140), "fading away");
    }

    #[test]
    fn the_blur_on_many_cores_is_the_blur_on_one() {
        for (w, h) in [(300, 200), (257, 131), (130, 129), (999, 140)] {
            let px: Vec<u32> = (0..w * h).map(|i| (i as u32).wrapping_mul(2_654_435_761) & 0xFF_FFFF).collect();
            let one = super::blur_on(&px, w, h, 14, 1);
            for cores in [2, 3, 4, 8] {
                assert!(one == super::blur_on(&px, w, h, 14, cores), "{w}x{h} on {cores}");
            }
        }
    }
}

#[cfg(test)]
mod rgba_at_tests {
    use super::*;

    #[test]
    fn opaque_pixels_are_copied_and_clear_ones_blended() {
        let mut c = Canvas::new(4, 2);
        c.px.fill(0xFF00_0000);
        // red opaque, green half, nothing
        let rgba = [255, 0, 0, 255, 0, 255, 0, 128, 9, 9, 9, 0];
        c.rgba_at(&rgba, 3, 1, 1, 1);
        assert_eq!(c.px[5], 0xFFFF_0000);
        assert_eq!(c.px[6] & 0x00FF_FF00, 0x0000_8000, "half green over black: {:08x}", c.px[6]);
        assert_eq!(c.px[7], 0xFF00_0000, "a clear pixel leaves what is there");
        assert_eq!(c.px[1], 0xFF00_0000, "outside the picture: untouched");
    }
}

#[cfg(test)]
mod speed_tests {
    use super::*;

    /// The blend without dividing gives what dividing gave, for every value it can meet.
    #[test]
    fn div255_is_exact() {
        for v in 0..=255 * 255 {
            assert_eq!(div255(v), (v + 127) / 255, "v = {v}");
        }
    }

    /// A picture at its own size, faded: the same pixels as each one scaled and laid over.
    #[test]
    fn a_fading_picture_row_by_row_is_the_same() {
        let (pw, ph) = (7usize, 5usize);
        let pic: Vec<u32> = (0..pw * ph).map(|i| rgba((i * 37) as u8, (i * 11) as u8, 200, (i * 53 % 256) as u8)).collect();
        for alpha in [1.0f32, 0.73, 0.5, 0.1] {
            let mut fast = Canvas::new(12, 9);
            fast.px.iter_mut().enumerate().for_each(|(i, p)| *p = 0xFF00_0000 | (i as u32 * 0x010305));
            let mut want = Canvas { px: fast.px.clone(), ..Canvas::new(12, 9) };
            let dst = Rect::new(3, 2, pw as i32, ph as i32);
            fast.picture_scaled(&pic, pw, ph, dst, alpha);
            for y in 0..ph {
                for x in 0..pw {
                    let i = (y + 2) * 12 + x + 3;
                    let p = pic[y * pw + x];
                    want.px[i] = over(want.px[i], if alpha < 1.0 { scale(p, alpha) } else { p });
                }
            }
            assert_eq!(fast.px, want.px, "alpha {alpha}");
        }
    }

    /// Only a part of the screen is drawn again, beside the picture, above or below it: nothing of the picture is
    /// touched, wherever that part is. (The owner's Server fell back to its login page so, 2026-12-31.)
    #[test]
    fn a_part_beside_a_picture_draws_nothing_of_it() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let dst = Rect::new(20, 10, 24, 16);
            for y in (0..48).step_by(4) {
                for x in (0..64).step_by(4) {
                    let mut c = Canvas::new(128, 96);
                    c.scale = s;
                    c.clip = Rect::new(x, y, 4, 4);
                    let p = c.phys(dst);
                    let pic = vec![0xFF12_3456u32; (p.w * p.h) as usize];
                    c.picture_scaled(&pic, p.w as usize, p.h as usize, dst, 1.0);
                    c.picture_scaled(&pic, p.w as usize, p.h as usize, dst, 0.5);
                    c.picture_scaled(&pic, 3, 3, dst, 1.0);
                    let seen = c.visible(dst);
                    let drawn = c.px.iter().filter(|&&p| p != Canvas::new(1, 1).px[0]).count();
                    assert_eq!(drawn, (seen.w * seen.h) as usize, "scale {s}, the part at {x}, {y}");
                }
            }
        }
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    /// A fill's quick ways (opaque: rows set; nothing: skipped) give what blending each pixel gives,
    /// at every scale, clipped, off the canvas, over see-through and solid pixels.
    #[test]
    fn a_fill_is_each_pixel_blended_whatever_its_colour() {
        for s in [1.0f32, 1.5, 2.0] {
            for color in [0xFF33_6699u32, 0x0000_0000, 0x8020_3040, 0x0011_2233, 0x0100_0000] {
                for r in [Rect::new(10, 10, 50, 40), Rect::new(-20, -5, 500, 30), Rect::new(390, 290, 50, 50), Rect::new(5, 5, 0, 9), Rect::new(600, 10, 9, 9)] {
                    let mut c = Canvas::scaled(400, 300, s);
                    for (i, p) in c.px.iter_mut().enumerate() {
                        *p = if i % 3 == 0 { 0 } else { 0xFF10_2030 + i as u32 % 200 };
                    }
                    c.clip = Rect::new(0, 0, 300, 250);
                    let mut want = Canvas::scaled(400, 300, s);
                    want.px = c.px.clone();
                    want.clip = c.clip;
                    let v = want.visible(r);
                    for y in v.y..v.bottom() {
                        for x in v.x..v.right() {
                            let i = y as usize * want.w + x as usize;
                            want.px[i] = over(want.px[i], color);
                        }
                    }
                    c.fill(r, color);
                    assert_eq!(c.px, want.px, "scale {s} colour {color:08x} {r:?}");
                }
            }
        }
    }

    /// Rectangles side by side meet at every scale: no gap, no overlap.
    #[test]
    fn neighbours_meet_at_every_scale() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let c = Canvas::scaled(400, 300, s);
            for x in 0..60 {
                let (a, b) = (c.phys(Rect::new(x, 3, 7, 5)), c.phys(Rect::new(x + 7, 3, 9, 5)));
                assert_eq!(a.right(), b.x, "scale {s} at {x}");
            }
        }
    }

    /// A fill covers scale x scale pixels for each unit; the logical screen is the physical one
    /// divided.
    #[test]
    fn a_fill_covers_its_physical_pixels() {
        let mut c = Canvas::scaled(40, 20, 2.0);
        assert_eq!(c.logical(), Rect::new(0, 0, 20, 10));
        c.fill(Rect::new(1, 1, 3, 2), 0xFF11_2233);
        assert_eq!(c.px.iter().filter(|&&p| p == 0xFF11_2233).count(), 6 * 4);
        assert_eq!(c.px[2 * 40 + 2], 0xFF11_2233);
        assert_eq!(c.px[2 * 40 + 1], 0, "left of it");
        // the clip is logical
        c.clip = Rect::new(0, 0, 2, 10);
        c.fill(Rect::new(0, 5, 10, 1), 0xFF44_5566);
        assert_eq!(c.px.iter().filter(|&&p| p == 0xFF44_5566).count(), 4 * 2);
    }

    /// A paint closure hears logical places and distances, so a 1-unit border is 2 pixels wide at 2.
    #[test]
    fn round_paints_in_logical_units() {
        let mut c = Canvas::scaled(80, 80, 2.0);
        c.round(Rect::new(5, 5, 20, 20), 4.0, |x, y, d| {
            assert!((5..25).contains(&x) && (5..25).contains(&y), "{x} {y}");
            if d > -1.0 { 0xFFFF_FFFF } else { 0xFF00_0000 }
        });
        // the middle of the left edge: two white pixels, then black
        let row = 30 * 80;
        assert_eq!(c.px[row + 10] & 0xFF, 0xFF);
        assert_eq!(c.px[row + 11] & 0xFF, 0xFF);
        assert_eq!(c.px[row + 12] & 0xFF, 0);
    }
}

#[cfg(test)]
mod buffer_scale_tests {
    use super::*;

    /// A program's 2x buffer at 200 %: its own pixels, one for one; at 100 % (a 2x buffer on a
    /// plain screen) each pixel the mean of four; a 1x buffer at 100 %: as before.
    #[test]
    fn a_buffer_goes_into_its_units() {
        // 4 x 2 pixels: red, green, blue, white in pairs of columns
        let pic: Vec<u32> = (0..8).map(|i| [0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0xFFFF_FFFF][i % 4]).collect();
        let mut c = Canvas::scaled(20, 20, 2.0);
        c.picture_into(&pic, 4, Rect::new(0, 0, 4, 2), Rect::new(1, 1, 2, 1), 0.0);
        assert_eq!(&c.px[2 * 20 + 2..2 * 20 + 6], &pic[0..4], "pixel for pixel at (2, 2)");
        let mut c = Canvas::new(10, 10);
        c.picture_into(&pic, 4, Rect::new(0, 0, 4, 2), Rect::new(0, 0, 2, 1), 0.0);
        assert_eq!(c.px[0], 0xFF7F_7F00, "red and green, two rows: their mean");
        assert_eq!(c.px[1], 0xFF7F_7FFF, "blue and white");
        let mut a = Canvas::new(10, 10);
        let mut b = Canvas::new(10, 10);
        a.picture_into(&pic, 4, Rect::new(0, 0, 4, 2), Rect::new(3, 3, 4, 2), 0.0);
        b.picture(&pic, 4, Rect::new(0, 0, 4, 2), 3, 3, 0.0);
        assert_eq!(a.px, b.px, "1x at 100 %: the old way exactly");
    }

    /// At 125 % wherever a window stands its picture is its own pixels, never larger than its place (the owner, 2027-01-01,
    /// dragging Firefox: "มันขยายหน้าต่างแว้บๆ": one pixel short, and the whole of it was drawn a quarter larger).
    #[test]
    fn a_window_keeps_its_size_wherever_it_is_dragged() {
        // units and what a program draws for them: rounded up, as Firefox does, down, or to the nearest, at every scale of ตั้งค่า
        let sizes = [(22, 10), (21, 11), (20, 12), (23, 13)];
        let scales = [1.0f32, 1.25, 1.5, 1.75, 2.0];
        let ways: [fn(f32) -> f32; 3] = [f32::ceil, f32::floor, f32::round];
        for k in 0..scales.len() * sizes.len() * ways.len() {
            let (s, (w, h), way) = (scales[k % 5], sizes[k / 5 % 4], ways[k / 20]);
            let (pw, ph) = (way(w as f32 * s) as usize, way(h as f32 * s) as usize);
            let pic: Vec<u32> = (0..pw * ph).map(|i| 0xFF00_0000 | (i + 1) as u32).collect();
            for at in 0..8 {
                let mut c = Canvas::scaled(80, 60, s);
                c.px.fill(0);
                let to = Rect::new(4 + at, 3 + at, w, h);
                c.picture_into(&pic, pw, Rect::new(0, 0, pw as i32, ph as i32), to, 0.0);
                let d = c.phys(to);
                for y in 0..60 {
                    for x in 0..80 {
                        let (sx, sy) = ((x - d.x).min(pw as i32 - 1), (y - d.y).min(ph as i32 - 1));
                        let inside = x >= d.x && y >= d.y && x < d.right() && y < d.bottom();
                        // the one pixel over at the far corner belongs to nobody
                        let corner = inside && x - d.x >= pw as i32 && y - d.y >= ph as i32;
                        let want = if inside && !corner { 0xFF00_0000 | (sy * pw as i32 + sx + 1) as u32 } else { 0 };
                        assert!(corner || c.px[(y * 80 + x) as usize] == want, "{s}: {w}x{h} as {pw}x{ph} at {at}: {x},{y}");
                    }
                }
            }
        }
        // a picture much smaller than its place fills it, and not a pixel more
        let mut c = Canvas::scaled(60, 40, 1.25);
        c.px.fill(0);
        c.picture_into(&[0xFFFF_FFFF; 50], 10, Rect::new(0, 0, 10, 5), Rect::new(4, 4, 24, 12), 0.0);
        let d = c.phys(Rect::new(4, 4, 24, 12));
        assert!((0..60 * 40).all(|i| (c.px[i as usize] != 0) == (i % 60 >= d.x && i % 60 < d.right() && i / 60 >= d.y && i / 60 < d.bottom())));
    }

    /// Rows copied sixteen at a time: every pixel as one by one, opaque or not, cut by the screen and the clip, a picture
    /// shorter than it says.
    #[test]
    fn a_picture_is_drawn_as_pixel_by_pixel() {
        let mut n = 7u32;
        let mut next = || {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            n >> 8
        };
        let pic: Vec<u32> = (0..70 * 30 - 25)
            .map(|i| {
                let v = next();
                // whole runs opaque, others mixed, clear and half clear
                if (i / 40) % 3 > 0 || v % 5 > 2 { 0xFF00_0000 | v } else if v % 5 == 0 { 0 } else { 0x8000_0000 | (v & 0x7F_7F7F) }
            })
            .collect();
        for (dx, dy, clip) in [(0, 0, Rect::new(0, 0, 90, 40)), (-7, -3, Rect::new(0, 0, 90, 40)), (33, 21, Rect::new(5, 5, 60, 30)), (3, 2, Rect::new(20, 4, 17, 9)), (200, 2, Rect::new(0, 0, 90, 40))] {
            let mut c = Canvas::new(90, 40);
            c.px.iter_mut().for_each(|p| *p = 0xFF00_0000 | next());
            c.clip = clip;
            let mut want = c.px.clone();
            let (src, r) = (Rect::new(2, 1, 66, 29), clip.intersect(&Rect::new(dx, dy, 66, 29)).intersect(&Rect::new(0, 0, 90, 40)));
            for y in r.y..r.bottom() {
                for x in r.x..r.right() {
                    if let Some(&p) = pic.get((y - dy + 1) as usize * 70 + (x - dx + 2) as usize) {
                        let i = y as usize * 90 + x as usize;
                        want[i] = over(want[i], p);
                    }
                }
            }
            c.picture(&pic, 70, src, dx, dy, 0.0);
            assert!(c.px == want, "at {dx},{dy}");
        }
    }
}

#[cfg(test)]
mod glass_tests {
    use super::*;

    /// A window that made no bamboo (Windows' solid ground) draws glass and frost over what is on
    /// the canvas: never a read past the end of the empty frost (2026-12-09: ใบไผ่'s choice boxes
    /// stopped it), the white under it darkened as the frost would be.
    #[test]
    fn glass_and_frost_without_bamboo_show_the_canvas_under_them() {
        for scale in [1.0f32, 1.5] {
            let mut c = Canvas::new(60, 40);
            c.scale = scale;
            c.px.fill(0xFFFF_FFFF);
            c.glass(Rect::new(4, 4, 30, 20), 10.0, &[], 0.45, 0.0);
            let mid = c.px[(14.0 * scale) as usize * 60 + (18.0 * scale) as usize];
            let g = (mid >> 8) & 0xFF;
            assert!((100..250).contains(&g), "white seen through, darkened: {mid:08x}");
            c.frost(Rect::new(0, 30, 10, 5), &[], 0.5);
            c.frost_round(Rect::new(20, 28, 30, 10), 4.0, &[], 0.5);
            // a frost shorter than the canvas (a size it was not made for): no read past it
            c.glass(Rect::new(0, 0, 60, 40), 0.0, &[0xFF00_0000; 10], 0.0, 0.0);
        }
    }

    /// A window growing or shrinking: nothing in it changes size, its edges, its title and its lights stay where a window has them.
    /// A buffer of the new size with the old page in its upper left: only that is drawn.
    #[test]
    fn only_what_is_drawn_of_a_picture_counts() {
        for (w, h, dw, dh) in [(400, 300, 250, 180), (400, 300, 400, 300), (400, 300, 400, 120), (2560, 1440, 300, 200), (3, 2, 2, 2), (1, 1, 1, 1)] {
            let px: Vec<u32> = (0..w * h).map(|i| if i % w < dw && i / w < dh { 0xff20_3040 } else { 0 }).collect();
            assert_eq!(solid_part((&px, w, h)), (dw, dh), "{w}x{h}");
        }
        assert_eq!(solid_part((&[0x8000_0000; 100], 10, 10)), (0, 0), "nothing solid");
        assert_eq!(solid_part((&[], 10, 10)), (0, 0));
        assert_eq!(solid_part((&[], 0, 0)), (0, 0));
    }

    #[test]
    fn a_window_on_its_way_is_not_stretched() {
        // a picture that says where each pixel came from
        let pic = |w: usize, h: usize, tag: u32| (0..w * h).map(|i| 0xff00_0000 | tag << 20 | (i / w) as u32 % 1024 << 10 | (i % w) as u32).collect::<Vec<u32>>();
        for scale in [1.0, 1.25, 2.0] {
            let big = |v: i32| (v as f32 * scale).round() as usize;
            let (w0, h0) = (big(600), big(400));
            let old = pic(w0, h0, 0);
            let mut c = Canvas::scaled(big(1000), big(700), scale);
            let (e, t) = (10.0, Some((28.0, 96.0)));
            // at its own size it is itself, every pixel
            c.picture_fitted((&old, w0, h0), Rect::new(8, 8, 600, 400), e, t, 1.0);
            let at = |c: &Canvas, r: Rect, x: usize, y: usize| { let p = c.phys(r); c.px[(p.y as usize + y) * c.w + p.x as usize + x] };
            let r = Rect::new(8, 8, 600, 400);
            assert!((0..h0).all(|y| (0..w0).all(|x| at(&c, r, x, y) == old[y * w0 + x])), "scale {scale}");
            for (r, name) in [(Rect::new(8, 8, 800, 520), "larger"), (Rect::new(8, 8, 480, 320), "smaller")] {
                c.picture_fitted((&old, w0, h0), r, e, t, 1.0);
                let p = c.phys(r);
                let (dw, dh) = (p.w as usize, p.h as usize);
                let (bar, body) = (big(10), big(100));
                assert_eq!(at(&c, r, 40, body), old[body * w0 + 40], "{name}: what is at the left is where it was");
                assert_eq!(at(&c, r, dw - 1, body), old[body * w0 + w0 - 1], "{name}: its right edge");
                assert_eq!(at(&c, r, 40, dh - 1), old[(h0 - 1) * w0 + 40], "{name}: its lower edge");
                assert_eq!(at(&c, r, dw / 2, bar), old[bar * w0 + w0 / 2], "{name}: its title");
                assert_eq!(at(&c, r, dw - big(40), bar), old[bar * w0 + w0 - big(40)], "{name}: its lights");
            }
        }
        // any size there can be, and a picture that is less than it says: nothing falls
        let p = pic(60, 40, 0);
        let mut c = Canvas::scaled(300, 200, 1.25);
        for (w, h) in [(1, 1), (2, 3), (5, 200), (230, 1), (400, 300), (61, 39)] {
            for t in [None, Some((28.0, 96.0)), Some((2.0, 4.0))] {
                c.picture_fitted((&p, 60, 40), Rect::new(-3, -3, w, h), 10.0, t, 0.7);
                c.picture_fitted((&p, 1, 1), Rect::new(3, 3, w, h), 10.0, t, 1.0);
            }
        }
        c.picture_fitted((&p, 90, 90), Rect::new(0, 0, 50, 50), 10.0, None, 1.0);
        // what is small in the last row is not drawn on down the window; what is wide is
        let mut r = vec![0xff10_1010; 200];
        r.extend(vec![0xfff0_f0f0; 600]);
        let plain = r.clone();
        r[300..360].fill(0xff00_80ff);
        r[20..30].fill(0xffff_ffff);
        assert!(ground(&r, 150) == plain);
        let glass: Vec<u32> = (0..800).map(|x| 0xff00_0000 | x * 7919 % 0xffffff).collect();
        assert!(ground(&glass, 150) == glass);
    }
}
