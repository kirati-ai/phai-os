//! The same picture on a second screen of another size: the desktop's own picture made as large as fits there, its shape
//! kept, in the middle, black beside it. Only what changed is made again. The arithmetic alone, so it is tested anywhere;
//! main_second.rs has the screen.

use crate::canvas::Rect;

/// Which pixels of the picture a row or column of the screen is made of, and how much of each (of 256).
#[derive(Debug, Clone, Default)]
struct Taps {
    /// The first pixel and where its weights begin; `each` weights for every one.
    first: Vec<u32>,
    each: usize,
    weights: Vec<u16>,
}

impl Taps {
    /// `from` pixels shown as `to`: between the two nearest when larger, all it covers when smaller.
    fn new(from: usize, to: usize) -> Taps {
        let step = from as f64 / to as f64;
        let reach = step.max(1.0);
        let each = ((2.0 * reach).ceil() as usize + 1).min(from);
        let (mut first, mut weights) = (Vec::with_capacity(to), Vec::with_capacity(to * each));
        for i in 0..to {
            let at = (i as f64 + 0.5) * step - 0.5;
            let begin = ((at - reach).floor() as i64 + 1).clamp(0, (from - each) as i64) as usize;
            let near = |k: usize| (1.0 - ((begin + k) as f64 - at).abs() / reach).max(0.0);
            let all: f64 = (0..each).map(near).sum();
            // whole numbers that add up to 256, so that white stays white
            let (mut so_far, mut given) = (0.0, 0);
            for k in 0..each {
                so_far += near(k);
                let upto = (so_far / all * 256.0).round() as u16;
                weights.push(upto - given);
                given = upto;
            }
            first.push(begin as u32);
        }
        // two are enough when nothing is made smaller: the third weighs nothing, on one side or the other
        if each == 3 && step <= 1.0 {
            let mut two = Vec::with_capacity(to * 2);
            for (f, w) in first.iter_mut().zip(weights.chunks_exact(3)) {
                if w[0] == 0 {
                    *f += 1;
                    two.extend_from_slice(&w[1..]);
                } else {
                    two.extend_from_slice(&w[..2]);
                }
            }
            return Taps { first, each: 2, weights: two };
        }
        Taps { first, each, weights }
    }

    fn of(&self, i: usize) -> (usize, &[u16]) {
        (self.first[i] as usize, &self.weights[i * self.each..(i + 1) * self.each])
    }

    /// The rows or columns of the screen that pixels `a..b` of the picture have a part in.
    fn touched(&self, a: usize, b: usize) -> (usize, usize) {
        let begin = self.first.partition_point(|&f| f as usize + self.each <= a);
        (begin, self.first.partition_point(|&f| (f as usize) < b).max(begin))
    }
}

/// A pixel's three colours, sixteen bits for each: all are weighed at once.
#[inline(always)]
fn wide(p: u32) -> u64 {
    (p & 0xFF_00FF) as u64 | (p as u64 >> 8 & 0xFF) << 32
}

/// Colours weighed by parts that add up to 256, as a pixel's four bytes.
#[inline(always)]
fn whole(sum: u64) -> [u8; 4] {
    let v = sum + 0x80_0080_0080 >> 8;
    [v as u8, (v >> 32) as u8, (v >> 16) as u8, 0]
}

/// How a picture of one size is shown on a screen of another.
#[derive(Debug, Clone)]
pub struct Mirror {
    from: (usize, usize),
    screen: (usize, usize),
    /// Where on the screen the picture is.
    pub place: Rect,
    across: Taps,
    down: Taps,
    /// Each hand's own, kept from one time to the next.
    desks: Vec<Bench>,
}

/// What one hand works with.
#[derive(Debug, Clone, Default)]
struct Bench {
    /// The picture's rows made as wide as the screen's, kept for the rows below that need them too, and which ones they are.
    rows: Vec<Vec<u8>>,
    held: Vec<usize>,
    /// A row on its way to the screen.
    line: Vec<u8>,
}

/// At most so many draw at once, and only where each has this many pixels or more.
const HANDS: usize = 4;
const WORTH: usize = 150_000;

/// The largest size of `from`'s shape inside `screen`, in the middle.
fn fit(from: (usize, usize), screen: (usize, usize)) -> Rect {
    let (fw, fh, sw, sh) = (from.0 as u64, from.1 as u64, screen.0 as u64, screen.1 as u64);
    // a pixel or two short of an edge (1366x768 on 1920x1080: 1079.5) fills it: no line of black for that
    let near = |v: u64, all: u64| if v + 2 >= all { all } else { v.max(1) };
    let (w, h) = if fw * sh >= fh * sw { (sw, near((fh * sw + fw / 2) / fw, sh)) } else { (near((fw * sh + fh / 2) / fh, sw), sh) };
    Rect::new(((sw - w) / 2) as i32, ((sh - h) / 2) as i32, w as i32, h as i32)
}

impl Mirror {
    /// None: one of them has no size.
    pub fn new(from: (usize, usize), screen: (usize, usize)) -> Option<Mirror> {
        if from.0 == 0 || from.1 == 0 || screen.0 == 0 || screen.1 == 0 {
            return None;
        }
        let place = fit(from, screen);
        let (across, down) = (Taps::new(from.0, place.w as usize), Taps::new(from.1, place.h as usize));
        Some(Mirror { from, screen, place, across, down, desks: Vec::new() })
    }

    pub fn is(&self, from: (usize, usize), screen: (usize, usize)) -> bool {
        self.from == from && self.screen == screen
    }

    /// The part of the screen to draw again when `r` of the picture (its pixels) changed.
    pub fn part(&self, r: Rect) -> Rect {
        let r = r.intersect(&Rect::new(0, 0, self.from.0 as i32, self.from.1 as i32));
        if r.is_empty() {
            return Rect::default();
        }
        let (x1, x2) = self.across.touched(r.x as usize, r.right() as usize);
        let (y1, y2) = self.down.touched(r.y as usize, r.bottom() as usize);
        Rect::new(self.place.x + x1 as i32, self.place.y + y1 as i32, (x2 - x1) as i32, (y2 - y1) as i32)
    }

    /// Draws `part` of the screen from the picture `px` into `out`, rows of `pitch` bytes (B, G, R and one not used); `tone`
    /// is what every colour goes through last. Nothing where a size is not what it was made for.
    pub fn draw(&mut self, px: &[u32], out: &mut [u8], pitch: usize, part: Rect, tone: impl Fn(u32) -> u32 + Sync) {
        let (sw, sh) = self.screen;
        if px.len() < self.from.0 * self.from.1 || pitch < sw * 4 || out.len() < pitch * (sh - 1) + sw * 4 {
            return;
        }
        let part = part.intersect(&Rect::new(0, 0, sw as i32, sh as i32));
        if part.is_empty() {
            return;
        }
        let much = part.w as usize * part.h as usize / WORTH;
        let hands = if much < 2 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(HANDS).min(much) };
        let mut desks = std::mem::take(&mut self.desks);
        desks.resize_with(desks.len().max(hands), Bench::default);
        let out = &mut out[part.y as usize * pitch..];
        let each = (part.h as usize).div_ceil(hands);
        if hands == 1 {
            self.rows(px, out, pitch, part, &mut desks[0], &tone);
        } else {
            std::thread::scope(|sc| {
                let (me, tone) = (&*self, &tone);
                let mut bands = out.chunks_mut(each * pitch).zip(&mut desks).take(hands).enumerate().map(|(i, (out, desk))| {
                    let y = part.y + (i * each) as i32;
                    (out, desk, Rect::new(part.x, y, part.w, (each as i32).min(part.bottom() - y)))
                });
                let mine = bands.next();
                for (out, desk, part) in bands {
                    sc.spawn(move || me.rows(px, out, pitch, part, desk, tone));
                }
                if let Some((out, desk, part)) = mine {
                    me.rows(px, out, pitch, part, desk, tone);
                }
            });
        }
        self.desks = desks;
    }

    /// `part` of the screen, `out` beginning at its first row.
    fn rows(&self, px: &[u32], out: &mut [u8], pitch: usize, part: Rect, desk: &mut Bench, tone: &(impl Fn(u32) -> u32 + Sync)) {
        let seen = part.intersect(&self.place);
        let same = self.from == (self.place.w as usize, self.place.h as usize);
        let n = self.down.each;
        desk.rows.resize_with(n, Vec::new);
        // the picture is another one since the last time
        desk.held.clear();
        desk.held.resize(n, usize::MAX);
        for y in part.y..part.bottom() {
            let row = &mut out[(y - part.y) as usize * pitch..][part.x as usize * 4..part.right() as usize * 4];
            if seen.is_empty() || y < seen.y || y >= seen.bottom() {
                row.fill(0);
                continue;
            }
            let (before, after) = ((seen.x - part.x) as usize * 4, (seen.right() - part.x) as usize * 4);
            row[..before].fill(0);
            row[after..].fill(0);
            let row = row[before..after].chunks_exact_mut(4);
            let (x1, x2, y) = ((seen.x - self.place.x) as usize, (seen.right() - self.place.x) as usize, (y - self.place.y) as usize);
            if same {
                for (d, s) in row.zip(&px[y * self.from.0..][x1..x2]) {
                    d.copy_from_slice(&tone(*s).to_le_bytes());
                }
                continue;
            }
            let (first, weights) = self.down.of(y);
            for (k, _) in weights.iter().enumerate().filter(|(_, w)| **w != 0) {
                let r = first + k;
                if desk.held[r % n] != r {
                    desk.held[r % n] = r;
                    stretch(&self.across, &px[r * self.from.0..][..self.from.0], x1, x2, &mut desk.rows[r % n]);
                }
            }
            let mut used = weights.iter().enumerate().filter(|(_, w)| **w != 0).map(|(k, w)| (&desk.rows[(first + k) % n], *w));
            // each row weighed is a pass of its own over whole bytes, which a processor does many at a time
            desk.line.clear();
            match (used.next(), used.next(), used.next()) {
                (Some((p, _)), None, _) => desk.line.extend_from_slice(p),
                (Some((p, a)), Some((q, b)), None) => desk.line.extend(p.iter().zip(q).map(|(&p, &q)| ((p as u16).wrapping_mul(a).wrapping_add((q as u16).wrapping_mul(b)).wrapping_add(128) >> 8) as u8)),
                _ => {
                    let used: Vec<(&[u8], u16)> = weights.iter().enumerate().filter(|(_, w)| **w != 0).map(|(k, w)| (&desk.rows[(first + k) % n][..], *w)).collect();
                    desk.line.resize((x2 - x1) * 4, 0);
                    // a few hundred bytes at a time: their sums stay near the processor
                    for (i, d) in desk.line.chunks_mut(512).enumerate() {
                        let mut sums = [128u16; 512];
                        for (r, w) in &used {
                            for (s, &p) in sums.iter_mut().zip(&r[i * 512..]) {
                                *s = s.wrapping_add((p as u16).wrapping_mul(*w));
                            }
                        }
                        for (d, s) in d.iter_mut().zip(&sums) {
                            *d = (s >> 8) as u8;
                        }
                    }
                }
            }
            for (d, s) in row.zip(desk.line.chunks_exact(4)) {
                d.copy_from_slice(&tone(u32::from_le_bytes([s[0], s[1], s[2], s[3]])).to_le_bytes());
            }
        }
    }
}

/// Columns `x1..x2` of the screen, from a row of the picture.
fn stretch(across: &Taps, src: &[u32], x1: usize, x2: usize, out: &mut Vec<u8>) {
    out.resize((x2 - x1) * 4, 0);
    let weights = &across.weights[x1 * across.each..x2 * across.each];
    let all = out.chunks_exact_mut(4).zip(&across.first[x1..x2]);
    if across.each == 2 {
        for ((d, &f), w) in all.zip(weights.chunks_exact(2)) {
            let two = &src[f as usize..f as usize + 2];
            d.copy_from_slice(&whole(wide(two[0]) * w[0] as u64 + wide(two[1]) * w[1] as u64));
        }
        return;
    }
    for ((d, &f), w) in all.zip(weights.chunks_exact(across.each)) {
        d.copy_from_slice(&whole(src[f as usize..].iter().zip(w).map(|(&p, &w)| wide(p) * w as u64).sum()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, seed: &mut u32) -> Vec<u32> {
        (0..n).map(|_| { *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); *seed >> 8 }).collect()
    }

    fn shown(m: &mut Mirror, px: &[u32]) -> Vec<u32> {
        let (w, h) = m.screen;
        let mut out = vec![0xEE; w * h * 4];
        m.draw(px, &mut out, w * 4, Rect::new(0, 0, w as i32, h as i32), |p| p);
        out.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])).collect()
    }

    #[test]
    fn it_fits_in_the_middle_with_its_shape() {
        assert_eq!(fit((1366, 768), (1920, 1080)), Rect::new(0, 0, 1920, 1080));
        assert_eq!(fit((1920, 1080), (1280, 1024)), Rect::new(0, 152, 1280, 720));
        assert_eq!(fit((1280, 1024), (1920, 1080)), Rect::new(285, 0, 1350, 1080));
        assert_eq!(fit((800, 600), (800, 600)), Rect::new(0, 0, 800, 600));
        assert_eq!(fit((5000, 1), (10, 1000)), Rect::new(0, 499, 10, 1));
        assert!(Mirror::new((0, 5), (10, 10)).is_none() && Mirror::new((5, 5), (10, 0)).is_none());
    }

    #[test]
    fn the_same_size_is_the_same_picture() {
        let px = noise(64 * 48, &mut 1);
        assert_eq!(shown(&mut Mirror::new((64, 48), (64, 48)).unwrap(), &px), px);
    }

    #[test]
    fn one_colour_stays_that_colour_and_the_rest_is_black() {
        for (from, to) in [((64, 48), (100, 50)), ((100, 50), (64, 48)), ((300, 200), (31, 77)), ((1, 1), (9, 7)), ((2, 3), (90, 71)), ((90, 71), (1, 1))] {
            for colour in [0xFFFFFF, 0x010203, 0xFF0000, 0x00FF00, 0x0000FF] {
                let mut m = Mirror::new(from, to).unwrap();
                let out = shown(&mut m, &vec![colour; from.0 * from.1]);
                for (i, p) in out.iter().enumerate() {
                    let inside = m.place.contains((i % to.0) as i32, (i / to.0) as i32);
                    assert_eq!(*p, if inside { colour } else { 0 }, "{from:?} on {to:?} at {i}");
                }
            }
        }
    }

    /// Against the plain way: every pixel by the two nearest each way, in real numbers.
    #[test]
    fn larger_it_is_between_the_nearest() {
        let (from, to) = ((136usize, 76usize), (192usize, 108usize));
        let px = noise(from.0 * from.1, &mut 5);
        let mut m = Mirror::new(from, to).unwrap();
        let out = shown(&mut m, &px);
        let (pw, ph) = (m.place.w as usize, m.place.h as usize);
        for y in 0..ph {
            for x in 0..pw {
                let at = |i: usize, n: usize, all: usize| ((i as f64 + 0.5) * all as f64 / n as f64 - 0.5).clamp(0.0, all as f64 - 1.0);
                let (sx, sy) = (at(x, pw, from.0), at(y, ph, from.1));
                let (x0, y0) = ((sx as usize).min(from.0 - 2), (sy as usize).min(from.1 - 2));
                let (kx, ky) = (sx - x0 as f64, sy - y0 as f64);
                let got = out[(y + m.place.y as usize) * to.0 + x + m.place.x as usize];
                for shift in [0, 8, 16] {
                    let c = |dx: usize, dy: usize| (px[(y0 + dy) * from.0 + x0 + dx] >> shift & 0xFF) as f64;
                    let want = (c(0, 0) * (1.0 - kx) + c(1, 0) * kx) * (1.0 - ky) + (c(0, 1) * (1.0 - kx) + c(1, 1) * kx) * ky;
                    assert!(((got >> shift & 0xFF) as f64 - want).abs() <= 2.6, "at {x},{y}: {got:06x}, {want}");
                }
            }
        }
    }

    /// Lines a pixel apart shown at a third are grey, not lines come and gone.
    #[test]
    fn smaller_nothing_is_left_out() {
        let px: Vec<u32> = (0..300 * 300).map(|i| if i % 300 % 2 == 0 { 0xFFFFFF } else { 0 }).collect();
        let out = shown(&mut Mirror::new((300, 300), (100, 100)).unwrap(), &px);
        assert!(out.iter().enumerate().filter(|(i, _)| (2..98).contains(&(i % 100))).all(|(_, p)| (0x60..0xA0).contains(&(p & 0xFF))));
    }

    /// Whatever part of the picture changed, drawing `part` of it alone leaves the screen as drawing it all would.
    #[test]
    fn the_part_is_all_that_changes() {
        let mut seed = 77;
        let mut r = |n: usize| { seed = u32::wrapping_mul(seed, 1664525).wrapping_add(1013904223); (seed >> 8) as usize % n };
        for round in 0..400 {
            let (from, to) = ((r(90) + 1, r(70) + 1), (r(120) + 1, r(120) + 1));
            let mut m = Mirror::new(from, to).unwrap();
            let mut px = noise(from.0 * from.1, &mut (round + 1));
            // a pitch wider than the row, and nothing written past a row's end
            let pitch = to.0 * 4 + 12;
            let mut out = vec![0xEE; pitch * to.1];
            let all = Rect::new(0, 0, to.0 as i32, to.1 as i32);
            m.draw(&px, &mut out, pitch, all, |p| p);
            for _ in 0..4 {
                let (x, y) = (r(from.0), r(from.1));
                let (w, h) = (r(from.0 - x) + 1, r(from.1 - y) + 1);
                for i in y..y + h {
                    for p in &mut px[i * from.0..][x..x + w] {
                        *p ^= 0xFFFFFF;
                    }
                }
                let part = m.part(Rect::new(x as i32, y as i32, w as i32, h as i32));
                m.draw(&px, &mut out, pitch, part, |p| p);
                let mut whole = vec![0xEE; pitch * to.1];
                m.draw(&px, &mut whole, pitch, all, |p| p);
                assert!(out == whole, "{from:?} on {to:?}, {x},{y} {w}x{h}: {part:?}");
            }
        }
    }

    /// Many hands leave what one does.
    #[test]
    fn many_hands_draw_the_same() {
        for (from, to) in [((640, 360), (1280, 1024)), ((1280, 1024), (900, 700))] {
            let px = noise(from.0 * from.1, &mut 9);
            let mut m = Mirror::new(from, to).unwrap();
            let all = shown(&mut m, &px);
            assert!(m.desks.len() > 1 || std::thread::available_parallelism().map_or(1, |n| n.get()) == 1);
            let mut out = vec![0xEE; to.0 * to.1 * 4];
            for y in 0..to.1 {
                m.draw(&px, &mut out, to.0 * 4, Rect::new(0, y as i32, to.0 as i32, 1), |p| p);
            }
            assert!(out.chunks_exact(4).zip(&all).all(|(a, b)| a == b.to_le_bytes()));
        }
    }

    #[test]
    fn odd_asks_draw_nothing_and_do_not_fall() {
        let mut m = Mirror::new((10, 10), (20, 20)).unwrap();
        let mut out = vec![7u8; 20 * 20 * 4];
        let all = Rect::new(0, 0, 20, 20);
        m.draw(&[0; 99], &mut out, 80, all, |p| p);
        m.draw(&[0; 100], &mut out[..1500], 80, all, |p| p);
        m.draw(&[0; 100], &mut out, 79, all, |p| p);
        m.draw(&[0; 100], &mut out, 80, Rect::new(30, 30, 5, 5), |p| p);
        assert!(out.iter().all(|&b| b == 7));
        assert!(m.part(Rect::new(-50, -50, 20, 20)).is_empty());
        m.draw(&[0; 100], &mut out, 80, Rect::new(-500, -500, 5000, 5000), |p| p | 0x112233);
        assert!(out.chunks_exact(4).all(|p| p == [0x33, 0x22, 0x11, 0]));
    }

    /// How long a whole picture takes: `cargo test --release -p phai-display mirror -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn how_fast() {
        for (from, to) in [((1366, 768), (1920, 1080)), ((1920, 1080), (1920, 1080)), ((1920, 1080), (1280, 720)), ((1366, 768), (3840, 2160))] {
            let px = noise(from.0 * from.1, &mut 3);
            let mut m = Mirror::new(from, to).unwrap();
            let mut out = vec![0u8; to.0 * to.1 * 4];
            let mut best = f64::MAX;
            for _ in 0..30 {
                let t = std::time::Instant::now();
                m.draw(&px, &mut out, to.0 * 4, Rect::new(0, 0, to.0 as i32, to.1 as i32), |p| p);
                best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            println!("{from:?} on {to:?}: {best:.2} ms");
        }
    }
}
