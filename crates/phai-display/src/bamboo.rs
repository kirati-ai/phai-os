//! The wallpaper: a bamboo grove at dusk, drawn once by the CPU at the screen's size (the same
//! scene as the admin pages' grove.js and grove.rs, blueprint 2.6): a green-black sky lit from the
//! upper left, soft lights far away, five depths of culms (round, lit on one side, nodes with their
//! ring and waxy band), leaves hanging from the nodes, light falling between them, mist, and the
//! edges darkened.

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        // xorshift32
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

type Rgb = [f32; 3];
/// A pixel being put together for a frame: four numbers, so the processor takes them at once (the fourth is nothing).
type Px = [f32; 4];

struct Buf {
    w: usize,
    h: usize,
    c: Vec<Rgb>,
    /// Where x = 0 of this buffer is on the screen (a culm drawn on its own, in its own strip).
    ox: i32,
    /// How covered each pixel is, 0..1, for a strip on its own (its colour then is premultiplied);
    /// empty for the screen itself.
    alpha: Vec<f32>,
}

impl Buf {
    fn screen(w: usize, h: usize) -> Buf {
        Buf { w, h, c: vec![[0.0; 3]; w * h], ox: 0, alpha: Vec::new() }
    }

    fn put(&mut self, x: i32, y: i32, col: Rgb, a: f32) {
        let x = x - self.ox;
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h || a <= 0.0 {
            return;
        }
        let i = y as usize * self.w + x as usize;
        let p = &mut self.c[i];
        let a = a.min(1.0);
        for k in 0..3 {
            p[k] = p[k] * (1.0 - a) + col[k] * a;
        }
        if let Some(q) = self.alpha.get_mut(i) {
            *q = *q * (1.0 - a) + a;
        }
    }

    fn add(&mut self, x: i32, y: i32, col: Rgb, a: f32) {
        let x = x - self.ox;
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let p = &mut self.c[y as usize * self.w + x as usize];
        for k in 0..3 {
            p[k] += col[k] * a;
        }
    }

    /// A soft disc: blended (`add` false) or added light.
    fn disc(&mut self, cx: f32, cy: f32, r: f32, col: Rgb, a: f32, soft: f32, add: bool) {
        let e = (r + soft).ceil() as i32;
        for y in (cy as i32 - e)..=(cy as i32 + e) {
            for x in (cx as i32 - e)..=(cx as i32 + e) {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                let k = ((r + soft * 0.5 - d) / soft.max(0.5)).clamp(0.0, 1.0);
                if k > 0.0 {
                    if add {
                        self.add(x, y, col, a * k);
                    } else {
                        self.put(x, y, col, a * k);
                    }
                }
            }
        }
    }
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    [r as f32, g as f32, b as f32]
}

/// A number 0..1 from `n`, the same each time (the wind's own, apart from the grove's Rng, so the
/// grove in the wind is the still grove, moved).
fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth chance along `x`, 0..1: random at each whole step, eased between, never repeating (the
/// owner, 2026-12-10: "ไม่ต้องเป็น loop นะ ให้เป็น random"). `seed` makes another one.
fn noise(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let n = i as i64 as u32;
    let (a, b) = (hash(n.wrapping_mul(2654435761) ^ seed), hash(n.wrapping_add(1).wrapping_mul(2654435761) ^ seed));
    a + (b - a) * f * f * (3.0 - 2.0 * f)
}

/// The wind in the grove at one moment (the login curtain, the owner, 2026-12-10: "ต้นไผ่แต่ละต้น
/// เอนไปมา พร้อมด้วย แสงฟองอากาศ ที่เห็น แสงระยิบระยับ", "เหมือนโดนลมพัด", "แสงข้างหลังให้เคลื่อนที่"):
/// gusts cross the grove from the left at random times and strengths, each culm bends with them as
/// a spring and springs back by its weight; the lights behind wander and dim as leaves pass them,
/// the beams drift; light bubbles rise and are blown aside, nodes and bubbles sparkle.
#[derive(Clone, Copy, Debug)]
pub struct Wind {
    /// Seconds: the same moment (and seed) draws the same picture.
    pub t: f32,
    /// 0..1: 0 still, 1 the curtain's wind.
    pub strength: f32,
    /// Another wind for another boot: the same seed, the same gusts.
    pub seed: u32,
}

impl Wind {
    /// How hard it blows at `x` (0..1 across the screen) now, 0..1: calm mostly, a gust now and
    /// then at no set time, reaching the right a couple of seconds after the left.
    fn gust(&self, x: f32, late: f32) -> f32 {
        let s = self.t - late - x * 1.8;
        let come = noise(s / 7.0, self.seed ^ 0x6057);
        let hard = 0.55 + 0.45 * noise(s / 2.3, self.seed ^ 0x51A7);
        ((come - 0.45) / 0.4).clamp(0.0, 1.0).powf(1.5) * hard
    }
}

/// One culm with its leaves, drawn once into its own strip, row by row: where the row starts on
/// the screen and its pixels (premultiplied colour and cover, 0..255).
struct Culm {
    /// Its depth (0 far .. 4 near) and the wind's numbers for it.
    depth: usize,
    x0: f32,
    thin: f32,
    phase: f32,
    /// The rows: (first x, pixels).
    rows: Vec<(i32, Vec<[u8; 4]>)>,
    /// Its nodes: (y, the lit side's x, half its width), for the glints.
    nodes: Vec<(f32, f32, f32)>,
    shade: f32,
}

/// A soft light far behind the culms.
#[derive(Clone, Copy)]
struct Light {
    x: f32,
    y: f32,
    r: f32,
    a: f32,
}

/// The grove drawn once in parts, put together again for each moment of the wind: the sky, the
/// lights behind, the culms back to front (the beams between the far and the near ones), bubbles,
/// mist and the darkened edges. [`Grove::still`] is the wallpaper; [`Grove::frame`] the curtain.
pub struct Grove {
    w: usize,
    h: usize,
    s: f32,
    /// The sky, 0x00RRGGBB (a quarter of the memory of its colours in f32).
    sky: Vec<u32>,
    lights: Vec<Light>,
    culms: Vec<Culm>,
    /// The beams' light at each pixel, 0..255 of [`BEAM_MAX`].
    beams: Vec<u8>,
    /// The edges' darkening at each pixel, 0..255 of 1.
    vignette: Vec<u8>,
    /// Each thread's piece of [`PIECE`] rows being put together in f32, kept so no frame allocates
    /// it again: never the whole screen (at 1280 x 800 that was 12 MB for as long as the login page
    /// showed; four pieces are 1 MB; the owner, 2026-12-15: phai-display at most 64 MiB).
    work: Vec<Vec<Px>>,
    /// The person's theme's colour (แผงควบคุม › ปรับแต่ง): the grove drawn green, turned to it as
    /// each band is finished ([`phai_surface::look::Tint`]); none for the bamboo's own green.
    tint: phai_surface::look::Tint,
}

const BEAM_MAX: f32 = 0.45;

/// The login page's moving wallpaper: the lake (its light on the water, its stars) or the grove in the wind.
pub enum Moving {
    Lake(crate::lake::Lake),
    Grove(Grove),
}

impl Moving {
    /// The person's own, at `w` x `h`.
    pub fn new(w: usize, h: usize, seed: u32) -> Moving {
        if crate::personalize::look().wallpaper == phai_surface::look::Wallpaper::Grove {
            Moving::Grove(Grove::new(w, h, seed))
        } else {
            Moving::Lake(crate::lake::Lake::new(w, h))
        }
    }

    pub fn size(&self) -> (usize, usize) {
        match self {
            Moving::Lake(l) => l.size(),
            Moving::Grove(g) => g.size(),
        }
    }

    /// The grove's parts on the graphics card; the lake is light enough for the processor.
    pub fn on_card(&self) -> Option<Card> {
        match self {
            Moving::Lake(_) => None,
            Moving::Grove(g) => g.on_card(),
        }
    }

    /// The first row that moves: a frame's change is from here down.
    pub fn top(&self) -> usize {
        match self {
            Moving::Lake(l) => l.top(),
            Moving::Grove(_) => 0,
        }
    }

    /// The picture `t` seconds after the page came up, put into `out`: empty, or an earlier frame of this same picture.
    pub fn frame_into(&mut self, t: f32, wind: Wind, out: &mut Vec<u32>) {
        match self {
            Moving::Lake(l) => l.frame_into(t, out),
            Moving::Grove(g) => g.frame_into(wind, out),
        }
    }

    pub fn frame_on(&self, card: &mut Card, wind: Wind) -> Option<Vec<u32>> {
        match self {
            Moving::Lake(_) => None,
            Moving::Grove(g) => g.frame_on(card, wind),
        }
    }

    pub fn frame_frosted_on(&self, card: &mut Card, wind: Wind) -> Option<(Vec<u32>, Vec<u32>)> {
        match self {
            Moving::Lake(_) => None,
            Moving::Grove(g) => g.frame_frosted_on(card, wind),
        }
    }
}

/// Rows put together at once in each thread (see [`Grove::work`]).
const PIECE: usize = 16;

/// The grove's own hue in degrees, between its culms (about 125) and the air behind them (about 150): a
/// theme turns it from here, so a blue theme gives blue bamboo (from 150 it came out teal, and orange pink).
const HUE: f32 = 132.0;

/// The grove at `w` x `h`, 0x00RRGGBB.
pub fn grove(w: usize, h: usize, seed: u32) -> Vec<u32> {
    grove_in(w, h, seed, crate::personalize::tint())
}

/// [`grove`] in `tint`: the grove's own green is made once for a size and seed and kept (making it
/// takes a second or more on a large screen), and a theme changes only its colour, laid over it on
/// every core, the very pixels [`Grove::still`] in that tint gives (the tint is its last step). A
/// theme switch takes a moment, not the grove's seconds (the owner, 2026-12-12: "สลับ theme ช้า").
/// One grove is kept, the screen's; another size or seed takes its place.
pub fn grove_in(w: usize, h: usize, seed: u32, tint: phai_surface::look::Tint) -> Vec<u32> {
    std::sync::Arc::unwrap_or_clone(grove_shared_in(w, h, seed, tint))
}

/// [`grove`] shared: in the grove's own green it is the very one kept (no second screen's worth of
/// memory for the wallpaper, 4 MB at 1280 x 800; the owner, 2026-12-15: phai-display at most 64 MiB);
/// in another colour a copy of its own, as a theme switch needs the green kept.
pub fn grove_shared(w: usize, h: usize, seed: u32) -> std::sync::Arc<Vec<u32>> {
    grove_shared_in(w, h, seed, crate::personalize::tint())
}

fn grove_shared_in(w: usize, h: usize, seed: u32, tint: phai_surface::look::Tint) -> std::sync::Arc<Vec<u32>> {
    let tint = tint.from_hue(HUE);
    use std::sync::{Arc, Mutex};
    type Kept = Option<(usize, usize, u32, Arc<Vec<u32>>)>;
    static KEPT: Mutex<Kept> = Mutex::new(None);
    let own = {
        let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        match &*k {
            Some((kw, kh, ks, px)) if (*kw, *kh, *ks) == (w, h, seed) => px.clone(),
            _ => {
                // the old one let go first: never two screens' worth held at once
                *k = None;
                let px = Arc::new(Grove::new_tinted(w, h, seed, phai_surface::look::Tint::NONE).still());
                *k = Some((w, h, seed, px.clone()));
                px
            }
        }
    };
    if tint.is_none() {
        return own;
    }
    Arc::new(tint_all((*own).clone(), tint))
}

/// `px` turned to `tint`'s colour, in bands on every core.
fn tint_all(mut px: Vec<u32>, tint: phai_surface::look::Tint) -> Vec<u32> {
    if tint.is_none() || px.is_empty() {
        return px;
    }
    let cores = cores();
    let band = px.len().div_ceil(cores).max(1);
    std::thread::scope(|sc| {
        for part in px.chunks_mut(band) {
            sc.spawn(move || part.iter_mut().for_each(|p| *p = tint.apply_px(*p)));
        }
    });
    px
}

impl Grove {
    /// The grove's parts at `w` x `h` (the same `seed`, the same grove), in the person's theme's
    /// colour now.
    pub fn new(w: usize, h: usize, seed: u32) -> Grove {
        Grove::new_tinted(w, h, seed, crate::personalize::tint())
    }

    /// [`Grove::new`] in the colour of `tint` (a theme's tile shows its own).
    pub fn new_tinted(w: usize, h: usize, seed: u32, tint: phai_surface::look::Tint) -> Grove {
        let tint = tint.from_hue(HUE);
        let mut rng = Rng(seed.max(1));
        let (wf, hf) = (w as f32, h as f32);
        let s = hf / 800.0;
        let mut sky = Buf::screen(w, h);
        // the sky: green-black, lit from the upper left
        let (top, bottom, glow) = (rgb(13, 44, 29), rgb(2, 8, 5), rgb(46, 130, 80));
        let (gx, gy) = (wf * 0.22, -hf * 0.15);
        for y in 0..h {
            let t = (y as f32 / hf).powf(0.8);
            let base = lerp(top, bottom, t);
            for x in 0..w {
                let d = ((x as f32 - gx).powi(2) + (y as f32 - gy).powi(2)).sqrt() / (hf * 1.1);
                let k = (1.0 - d).max(0.0).powi(2) * 0.55;
                sky.c[y * w + x] = [base[0] + glow[0] * k, base[1] + glow[1] * k, base[2] + glow[2] * k];
            }
        }
        // far lights through the leaves (drawn each moment, where the wind has them)
        let lights: Vec<Light> = (0..46)
            .map(|_| {
                let (x, y, r) = (rng.range(0.0, wf), rng.range(0.0, hf * 0.7), rng.range(4.0, 26.0) * s);
                Light { x, y, r, a: rng.range(0.04, 0.13) }
            })
            .collect();
        let fog = rgb(14, 48, 33);
        let layers: [(usize, f32, f32, f32); 5] = [(17, 6.0, 10.0, 0.74), (12, 10.0, 17.0, 0.55), (8, 17.0, 27.0, 0.34), (5, 28.0, 44.0, 0.14), (3, 52.0, 80.0, 0.0)];
        let mut culms = Vec::new();
        for (li, &(n, wmin, wmax, fogk)) in layers.iter().enumerate() {
            for ci in 0..n {
                let width = rng.range(wmin, wmax) * s;
                let x0 = rng.range(-0.04, 1.04) * wf;
                let lean = rng.range(-0.07, 0.07) * hf;
                let bend = rng.range(-0.03, 0.03) * hf;
                let hue = rng.next();
                let base = if hue < 0.2 { rgb(104, 140, 64) } else if hue < 0.75 { rgb(60, 124, 66) } else { rgb(38, 92, 52) };
                let shade = 0.55 + 0.45 * (li as f32 / 4.0);
                let seg = rng.range(0.15, 0.26) * hf * (0.6 + 0.4 * li as f32 / 4.0).max(0.6);
                let first = rng.range(0.0, seg);
                let grain = rng.range(0.0, std::f32::consts::TAU);
                let cx = |y: f32| x0 + lean * (y / hf) + bend * (std::f32::consts::PI * y / hf).sin();
                // its own strip: as wide as it leans and bends, with room for its leaves
                let reach = width + 0.14 * hf + 4.0;
                let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                for y in [0.0, hf * 0.25, hf * 0.5, hf * 0.75, hf] {
                    lo = lo.min(cx(y));
                    hi = hi.max(cx(y));
                }
                let ox = (lo - reach).floor() as i32;
                let sw = ((hi + reach).ceil() as i32 - ox).max(1) as usize;
                let mut b = Buf { w: sw, h, c: vec![[0.0; 3]; sw * h], ox, alpha: vec![0.0; sw * h] };
                let mut nodes = Vec::new();
                for y in 0..h {
                    let yf = y as f32;
                    // the nearest node
                    let k = ((yf - first) / seg).round();
                    let yn = first + k * seg;
                    let dn = yf - yn;
                    let bulge = 1.0 + 0.07 * (-(dn / (2.5 * s)).powi(2)).exp();
                    let half = width * 0.5 * bulge;
                    let c = cx(yf);
                    for x in (c - half - 1.0).floor() as i32..=(c + half + 1.0).ceil() as i32 {
                        let u = (x as f32 + 0.5 - c) / half;
                        let cov = (half - (x as f32 + 0.5 - c).abs() + 0.5).clamp(0.0, 1.0);
                        if cov <= 0.0 {
                            continue;
                        }
                        let u = u.clamp(-1.0, 1.0);
                        let nz = (1.0 - u * u).max(0.0).sqrt();
                        let lambert = (-0.55 * u + 0.8 * nz).max(0.0);
                        let streak = 1.0 + 0.07 * (u * 23.0 + grain).sin();
                        let mut col = [base[0] * (0.22 + 0.9 * lambert) * streak * shade, base[1] * (0.22 + 0.9 * lambert) * streak * shade, base[2] * (0.22 + 0.9 * lambert) * streak * shade];
                        let spec = (-((u + 0.45) / 0.13).powi(2)).exp() * 0.32 * shade;
                        for (k, v) in [175.0, 235.0, 190.0].iter().enumerate() {
                            col[k] += v * spec;
                        }
                        // the node: a bright ring, a dark line under it, the waxy band below
                        if dn.abs() < 1.6 * s {
                            col = lerp(col, rgb(190, 225, 170), 0.35 * shade);
                        } else if dn > 0.0 && dn < 4.0 * s {
                            col = [col[0] * 0.62, col[1] * 0.62, col[2] * 0.62];
                        } else if dn > 0.0 && dn < 14.0 * s {
                            col = lerp(col, rgb(170, 200, 175), 0.09);
                        }
                        let edge = (1.0 - (u.abs() - 0.82).max(0.0) / 0.18 * 0.5).max(0.4);
                        col = [col[0] * edge, col[1] * edge, col[2] * edge];
                        col = lerp(col, fog, fogk);
                        b.put(x, y as i32, col, cov);
                    }
                    if dn.abs() < 0.5 && (0.0..hf).contains(&yn) {
                        nodes.push((yn, c - 0.45 * half, half));
                    }
                }
                // leaves from the upper nodes: a node's branch and its leaves grow on one side only,
                // the next node's on the other, never both sides of one node (the owner,
                // 2026-12-10: "ตาไผ่ ออกใบ สลับป้อง กัน ซ้ายขวา ในข้อเดียวกัน ไม่มี ออก ซ้ายขวา พร้อมกัน")
                if li >= 1 {
                    let mut yn = first;
                    let mut node_side = if hash((li * 64 + ci) as u32 * 3 + 4) < 0.5 { -1.0 } else { 1.0 };
                    while yn < hf * 0.8 {
                        if rng.next() < 0.45 {
                            let count = 2 + (rng.next() * 4.0) as usize;
                            for _ in 0..count {
                                // drawn still, so every other leaf and culm stays as it was
                                let _ = rng.next();
                                let side = node_side;
                                let ang = rng.range(0.25, 1.15);
                                let len = rng.range(0.055, 0.12) * hf * (0.5 + 0.5 * li as f32 / 4.0);
                                let wmax = len * rng.range(0.10, 0.15);
                                let (sx, sy) = (cx(yn) + side * width * 0.4, yn);
                                let (dx, dy) = (side * ang.cos(), ang.sin() * 0.6);
                                let steps = (len / 1.2) as usize + 2;
                                let leaf = lerp(rgb(34, 92, 46), rgb(70, 130, 60), rng.next());
                                for i in 0..steps {
                                    let t = i as f32 / steps as f32;
                                    let (px, py) = (sx + dx * len * t, sy + dy * len * t + len * 0.35 * t * t);
                                    let r = wmax * 0.5 * (std::f32::consts::PI * t.powf(0.75)).sin().max(0.0);
                                    let lit = 0.55 + 0.45 * (1.0 - t);
                                    let col = lerp([leaf[0] * lit * shade, leaf[1] * lit * shade, leaf[2] * lit * shade], fog, fogk);
                                    b.disc(px, py, r.max(0.4), col, 1.0, 1.0, false);
                                }
                            }
                        }
                        node_side = -node_side;
                        yn += seg;
                    }
                }
                // kept row by row, only where it covers anything
                let rows = (0..h)
                    .map(|y| {
                        let row = &b.alpha[y * sw..(y + 1) * sw];
                        match (row.iter().position(|&a| a > 0.002), row.iter().rposition(|&a| a > 0.002)) {
                            (Some(a), Some(z)) => (ox + a as i32, (a..=z).map(|x| {
                                let (c, al) = (b.c[y * sw + x], b.alpha[y * sw + x]);
                                [c[0].clamp(0.0, 255.0) as u8, c[1].clamp(0.0, 255.0) as u8, c[2].clamp(0.0, 255.0) as u8, (al * 255.0).round().clamp(0.0, 255.0) as u8]
                            }).collect()),
                            _ => (0, Vec::new()),
                        }
                    })
                    .collect();
                let id = (li * 64 + ci) as u32;
                culms.push(Culm { depth: li, x0, thin: hash(id * 3 + 1), phase: hash(id * 3 + 2) * std::f32::consts::TAU, rows, nodes, shade });
            }
        }
        // light falls between the far culms, before the near ones stand in front of it
        let beam_list = [(0.18, 26.0), (0.33, 14.0), (0.47, 34.0), (0.62, 12.0), (0.78, 22.0)];
        let (ca, sa) = (0.42f32.cos(), 0.42f32.sin());
        let mut beams = vec![0u8; w * h];
        for y in 0..h {
            let fall = (1.0 - y as f32 / hf).max(0.0).powf(1.4);
            for x in 0..w {
                let v = x as f32 * ca - y as f32 * sa;
                let mut k = 0.0;
                for &(c, bw) in &beam_list {
                    let d = (v - c * wf * ca) / (bw * s * 2.2);
                    k += (-d * d).exp();
                }
                let a = k * fall * 0.10;
                if a > 0.002 {
                    beams[y * w + x] = (a / BEAM_MAX * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        let mut vignette = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 / wf - 0.5, y as f32 / hf - 0.45);
                let v = 1.0 - 0.75 * (dx * dx * 1.3 + dy * dy * 1.6).powf(1.1);
                vignette[y * w + x] = (v.max(0.25) * 255.0).round() as u8;
            }
        }
        let sky = sky.c.iter().map(|p| (p[0].clamp(0.0, 255.0) as u32) << 16 | (p[1].clamp(0.0, 255.0) as u32) << 8 | p[2].clamp(0.0, 255.0) as u32).collect();
        Grove { w, h, s, sky, lights, culms, beams, vignette, work: Vec::new(), tint }
    }

    /// Its size, as made.
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// The grove standing still: the wallpaper.
    pub fn still(&mut self) -> Vec<u32> {
        self.compose(None)
    }

    /// The grove at one moment of `wind`.
    pub fn frame(&mut self, wind: Wind) -> Vec<u32> {
        let mut out = Vec::new();
        self.frame_into(wind, &mut out);
        out
    }

    /// [`Grove::frame`] into `out`, whatever it held: a frame's memory used again costs the kernel nothing.
    pub fn frame_into(&mut self, wind: Wind, out: &mut Vec<u32>) {
        let ok = wind.t.is_finite() && wind.strength.is_finite() && wind.strength > 0.0;
        self.compose_to(ok.then_some(Wind { strength: wind.strength.min(1.0), ..wind }), cores(), out);
    }

    fn compose(&mut self, wind: Option<Wind>) -> Vec<u32> {
        self.compose_in(wind, cores())
    }

    /// Where the wind has everything at one moment, worked out once for the whole screen: the
    /// lights, each culm's push and its glints, the beams' drift, the bubbles (drawn then by the
    /// CPU in bands of rows, or by the graphics card).
    fn plan(&self, wind: Option<Wind>) -> Plan {
        let (w, h, s) = (self.w, self.h, self.s);
        let (wf, hf) = (w as f32, h as f32);
        let mut back = Vec::with_capacity(self.lights.len());
        for (i, l) in self.lights.iter().enumerate() {
            let (mut x, mut y, mut a) = (l.x, l.y, l.a);
            if let Some(v) = wind {
                // the lights behind: each wandering its own way, dimmed as leaves pass before it
                let k = i as u32 * 7 + v.seed;
                let pace = v.t / (7.0 + 5.0 * hash(k));
                x += (noise(pace, k ^ 0x11) - 0.5) * 110.0 * s * v.strength;
                y += (noise(pace, k ^ 0x22) - 0.5) * 56.0 * s * v.strength;
                let leaves = noise(v.t / (1.2 + 1.6 * hash(k + 1)), k ^ 0x33);
                a *= 1.0 - v.strength * (0.55 - 0.85 * leaves).clamp(-0.45, 0.6) - 0.25 * v.strength * v.gust(x / wf, 0.0);
            }
            back.push(Mark::Disc { x, y, r: l.r, col: rgb(120, 235, 165), a: a.max(0.0), soft: l.r * 0.6 });
        }
        // the beams drift with the light through the moving leaves
        let shift = wind.map_or(0, |v| ((noise(v.t / 6.0, v.seed ^ 0xBEA) - 0.5) * 90.0 * s * v.strength + v.gust(0.5, 0.0) * 30.0 * s * v.strength) as i32);
        let mut blows = Vec::with_capacity(self.culms.len());
        let mut glints = Vec::with_capacity(self.culms.len());
        for (ci, c) in self.culms.iter().enumerate() {
            // the wind at this culm now (the owner, 2026-12-10: "ไหลตลอดเวลา โยกไปโยกมา แรงบ้าง เบาบ้าง"):
            // it rocks to and fro all the time, how far rising and falling at random (gentle, then
            // stronger), further in a gust, which also leans it with the wind (a little late, as a
            // spring); neighbours rock nearly together, as one breath of wind passes them; a thin
            // one further and quicker, the near ones more
            let blow = match wind {
                Some(v) => {
                    let at = c.x0 / wf;
                    let depth = 0.55 + 0.2 * c.depth as f32;
                    let late = v.gust(at, 0.5);
                    let now = v.gust(at, 0.0);
                    let how_hard = 0.2 + 0.8 * noise(v.t / 5.0 - at * 0.8, v.seed ^ 0xB2EE).powf(1.3);
                    let reach = v.strength * hf * depth * (0.7 + 0.6 * c.thin);
                    let beat = v.t * (0.75 + 0.8 * c.thin) - at * 2.4 + c.phase * 0.35;
                    let rock = reach * (0.012 + 0.034 * how_hard + 0.03 * now) * beat.sin();
                    let lean = reach * (0.004 + 0.05 * late);
                    rock + lean
                }
                None => 0.0,
            };
            let mut g = Vec::new();
            // leaning left, into the light (it comes from the upper left), its nodes glint
            if let Some(v) = wind {
                let catch = (-blow / (0.04 * hf)).clamp(0.0, 1.0);
                for (k, &(ny, nx, half)) in c.nodes.iter().enumerate() {
                    let tw = noise(v.t / 1.3, (ci * 31 + k) as u32 ^ v.seed).powi(3);
                    let a = (catch * 0.7 + tw * 0.3) * c.shade * 0.45 * v.strength;
                    if a > 0.02 {
                        let off = blow * (1.0 - ny / hf).max(0.0).powi(2);
                        g.push(Mark::Disc { x: nx + off, y: ny, r: (half * 0.3).max(1.2 * s), col: rgb(235, 255, 220), a, soft: (half * 0.4).max(1.5 * s) });
                    }
                }
            }
            blows.push(blow);
            glints.push(g);
        }
        let front = wind.map_or_else(Vec::new, |v| bubbles(w, h, v, s));
        Plan { back, shift, blows, glints, front }
    }

    /// The beams go in after the far culms (depth 0-2), before the near ones stand in front.
    fn beams_after(&self) -> Option<usize> {
        self.culms.iter().rposition(|c| c.depth <= 2)
    }

    /// The grove drawn in `cores` bands of rows at once (1: all in this thread).
    fn compose_in(&mut self, wind: Option<Wind>, cores: usize) -> Vec<u32> {
        let mut out = Vec::new();
        self.compose_to(wind, cores, &mut out);
        out
    }

    fn compose_to(&mut self, wind: Option<Wind>, cores: usize, out: &mut Vec<u32>) {
        let (w, h) = (self.w, self.h);
        let hf = h as f32;
        let Plan { back, shift, blows, glints, front } = self.plan(wind);
        let beams_after = self.beams_after();
        out.resize(w * h, 0);
        let cores = cores.max(1);
        let band = h.div_ceil(cores).max(1);
        let Grove { sky, culms, beams, vignette, work, tint, .. } = self;
        work.resize_with(cores, Vec::new);
        let tint = *tint;
        let job = |y0: usize, c: &mut [Px], out: &mut [u32]| {
            let y1 = y0 + c.len() / w;
            for (d, &p) in c.iter_mut().zip(&sky[y0 * w..y1 * w]) {
                *d = [((p >> 16) & 0xFF) as f32, ((p >> 8) & 0xFF) as f32, (p & 0xFF) as f32, 0.0];
            }
            for m in &back {
                m.draw(c, w, y0, y1);
            }
            for (ci, cu) in culms.iter().enumerate() {
                let blow = blows[ci];
                for y in y0..y1 {
                    let (x0, px) = &cu.rows[y];
                    if px.is_empty() {
                        continue;
                    }
                    // its foot stays, its top goes furthest
                    let off = blow * (1.0 - y as f32 / hf).max(0.0).powi(2);
                    let (whole, frac) = (off.floor() as i32, off - off.floor());
                    let row = &mut c[(y - y0) * w..(y - y0 + 1) * w];
                    // each pixel the strip's two nearest, so it slides smoothly: pixel j between px[j - 1] and px[j], nothing past its ends
                    let first = x0 + whole;
                    let (from, to) = ((-first).max(0) as usize, ((w as i32 - first).max(0) as usize).min(px.len() + 1));
                    if from >= to {
                        continue;
                    }
                    let mix = |d: &mut Px, p: [u8; 4], q: [u8; 4]| {
                        let m: Px = std::array::from_fn(|k| q[k] as f32 + (p[k] as f32 - q[k] as f32) * frac);
                        let keep = 1.0 - m[3] * (1.0 / 255.0);
                        *d = std::array::from_fn(|k| m[k] + d[k] * keep);
                    };
                    let row = &mut row[(first + from as i32) as usize..(first + to as i32) as usize];
                    let at = |k: usize| px.get(k).copied().unwrap_or([0; 4]);
                    let (inner, end) = (from.max(1), to.min(px.len()));
                    if from == 0 {
                        mix(&mut row[0], [0; 4], at(0));
                    }
                    if inner < end {
                        for (d, two) in row[inner - from..end - from].iter_mut().zip(px[inner - 1..end].windows(2)) {
                            mix(d, two[0], two[1]);
                        }
                    }
                    if to == px.len() + 1 && to > 1 {
                        mix(&mut row[to - 1 - from], at(to - 2), [0; 4]);
                    }
                }
                for m in &glints[ci] {
                    m.draw(c, w, y0, y1);
                }
                if Some(ci) == beams_after {
                    let from = (shift.max(0) as usize).min(w);
                    let to = (w as i32 + shift.min(0)).max(0) as usize;
                    for y in y0..y1 {
                        if from >= to {
                            break;
                        }
                        let light = &beams[y * w + (from as i32 - shift) as usize..y * w + (to as i32 - shift) as usize];
                        for (d, &a) in c[(y - y0) * w + from..(y - y0) * w + to].iter_mut().zip(light) {
                            let a = a as f32 * (BEAM_MAX / 255.0);
                            *d = [d[0] + 150.0 * a, d[1] + 255.0 * a, d[2] + 190.0 * a, 0.0];
                        }
                    }
                }
            }
            for m in &front {
                m.draw(c, w, y0, y1);
            }
            // mist at the foot, the edges darkened
            let mist = rgb(8, 28, 18);
            for y in y0..y1 {
                let t = (((y as f32 / hf) - 0.82).max(0.0) / 0.18) * 0.45;
                let row = (y - y0) * w..(y - y0 + 1) * w;
                finish_row(&mut out[row.clone()], &c[row], &vignette[y * w..(y + 1) * w], mist, t);
            }
            // the theme's colour, this band's alone (so in the bands' threads)
            tint.apply_row(out);
        };
        // a band put together a piece of PIECE rows at a time in its thread's own small buffer (the
        // job sets every pixel of the piece from the sky first, so what it held does not matter)
        let run = |y0: usize, out: &mut [u32], piece: &mut Vec<Px>| {
            for (k, o) in out.chunks_mut(PIECE * w).enumerate() {
                let n = o.len();
                piece.resize(n, [0.0; 4]);
                job(y0 + k * PIECE, &mut piece[..n], o);
            }
        };
        if cores == 1 || w * h < 64 * 64 {
            run(0, out, &mut work[0]);
        } else {
            std::thread::scope(|sc| {
                for (i, (o, piece)) in out.chunks_mut(band * w).zip(work.iter_mut()).enumerate() {
                    let run = &run;
                    sc.spawn(move || run(i * band, o, piece));
                }
            });
        }
    }
}

/// The threads a frame is shared among.
fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8)
}

/// A row put together turned to the screen's pixels: `t` of the mist laid over it, darkened by its edges' `v` (0..255 of 1). Eight
/// pixels at a time, so the compiler does them together: one by one it was half of the whole frame.
fn finish_row(out: &mut [u32], row: &[Px], edges: &[u8], mist: Rgb, t: f32) {
    const N: usize = 8;
    let one = |c: f32, k: usize, v: f32| ((c + (mist[k] - c) * t) * v).clamp(0.0, 255.0) as i32 as u32;
    let (outs, out_end) = out.as_chunks_mut::<N>();
    let (rows, row_end) = row.as_chunks::<N>();
    let (edge, edge_end) = edges.as_chunks::<N>();
    for ((o, p), e) in outs.iter_mut().zip(rows).zip(edge) {
        let v = e.map(|e| e as f32 * (1.0 / 255.0));
        let mut q = [0u32; N];
        for k in 0..3 {
            let c: [f32; N] = std::array::from_fn(|i| p[i][k]);
            for i in 0..N {
                q[i] = q[i] << 8 | one(c[i], k, v[i]);
            }
        }
        *o = q;
    }
    for ((o, p), &e) in out_end.iter_mut().zip(row_end).zip(edge_end) {
        *o = (0..3).fold(0, |q, k| q << 8 | one(p[k], k, e as f32 * (1.0 / 255.0)));
    }
}

/// Where the wind has the grove at one moment ([`Grove::plan`]).
struct Plan {
    back: Vec<Mark>,
    shift: i32,
    blows: Vec<f32>,
    glints: Vec<Vec<Mark>>,
    front: Vec<Mark>,
}

/// The grove's parts on the graphics card (Phai Studio's phai-gpu).
#[cfg(feature = "gpu")]
pub type Card = phai_gpu::grove::Grove;

/// A build without the graphics card (the feature gpu off): never made.
#[cfg(not(feature = "gpu"))]
pub struct Card(());

/// The card's name and kind, for the log.
#[cfg(feature = "gpu")]
pub fn card_name(c: &Card) -> &str {
    &c.adapter
}

/// The card's name and kind, for the log.
#[cfg(not(feature = "gpu"))]
pub fn card_name(_: &Card) -> &str {
    ""
}

/// A build without the graphics card: the CPU draws, always.
#[cfg(not(feature = "gpu"))]
impl Grove {
    pub fn on_card(&self) -> Option<Card> {
        None
    }

    pub fn frame_on(&self, _: &mut Card, _: Wind) -> Option<Vec<u32>> {
        None
    }

    pub fn frame_frosted_on(&self, _: &mut Card, _: Wind) -> Option<(Vec<u32>, Vec<u32>)> {
        None
    }
}

/// The grove put together by the graphics card (Phai Studio's phai-gpu, the owner, 2026-12-11:
/// both editions): the same parts, the same plan, laid by the card instead of the CPU's bands.
#[cfg(feature = "gpu")]
impl Grove {
    /// The grove's parts on the card, or None (no card, `PHAI_GPU=off`, or more than it holds).
    pub fn on_card(&self) -> Option<Card> {
        let h = self.h;
        let strips = self
            .culms
            .iter()
            .map(|c| {
                let lo = c.rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.0).min().unwrap_or(0);
                let hi = c.rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.0 + r.1.len() as i32).max().unwrap_or(lo + 1).max(lo + 1);
                let width = (hi - lo) as usize;
                let mut px = vec![[0u8; 4]; width * h];
                for (y, (x0, row)) in c.rows.iter().enumerate() {
                    let at = y * width + (x0 - lo).max(0) as usize;
                    px[at..at + row.len()].copy_from_slice(row);
                }
                phai_gpu::grove::Strip { x: lo, width: width as u32, px }
            })
            .collect();
        phai_gpu::grove::Grove::new(&phai_gpu::grove::Parts {
            width: self.w as u32,
            height: h as u32,
            sky: &self.sky,
            strips,
            beams: &self.beams,
            beam_max: BEAM_MAX,
            vignette: &self.vignette,
            beams_after: self.beams_after(),
        })
    }

    /// The grove at one moment of `wind`, laid by `card` (made by [`Grove::on_card`] from this
    /// grove): None if the card failed (the CPU draws it then).
    pub fn frame_on(&self, card: &mut Card, wind: Wind) -> Option<Vec<u32>> {
        self.on(card, wind, false).map(|(g, _)| g)
    }

    /// The grove and its [`frost`] for the login card's glass, both made by the card (Studio's
    /// phai-gpu `frame_frosted`, the processor's frost to the step), read back together: the
    /// processor's frost was the most of a frame (2560 x 1600: 29 ms against the grove's 14).
    pub fn frame_frosted_on(&self, card: &mut Card, wind: Wind) -> Option<(Vec<u32>, Vec<u32>)> {
        self.on(card, wind, true).and_then(|(g, f)| Some((g, f?)))
    }

    fn on(&self, card: &mut Card, wind: Wind, frosted: bool) -> Option<(Vec<u32>, Option<Vec<u32>>)> {
        let ok = wind.t.is_finite() && wind.strength.is_finite() && wind.strength > 0.0;
        let p = self.plan(ok.then_some(Wind { strength: wind.strength.min(1.0), ..wind }));
        let lights = |m: &[Mark]| m.iter().map(Mark::light).collect::<Vec<_>>();
        let glints: Vec<_> = p.glints.iter().map(|g| lights(g)).collect();
        let m = phai_gpu::grove::Moment { blows: &p.blows, back: &lights(&p.back), glints: &glints, front: &lights(&p.front), shift: p.shift };
        let got = if frosted { card.frame_frosted(&m).map(|(g, f)| (g, Some(f))) } else { card.frame(&m).map(|g| (g, None)) };
        // the card lays the bamboo's green: the theme's colour after
        got.map(|(g, f)| (self.tinted(g), f.map(|f| self.tinted(f))))
    }

    /// `px` turned to the theme's colour, in bands at once.
    fn tinted(&self, px: Vec<u32>) -> Vec<u32> {
        tint_all(px, self.tint)
    }
}

/// Light put on the grove (added, never covering), drawn band by band.
enum Mark {
    /// A soft disc of light.
    Disc { x: f32, y: f32, r: f32, col: Rgb, a: f32, soft: f32 },
    /// One pixel's light (a star's ray).
    Px { x: i32, y: i32, col: Rgb, a: f32 },
}

impl Mark {
    /// The same light for the graphics card.
    #[cfg(feature = "gpu")]
    fn light(&self) -> phai_gpu::grove::Light {
        match *self {
            Mark::Disc { x, y, r, col, a, soft } => phai_gpu::grove::Light::Disc { x, y, r, col, a, soft },
            Mark::Px { x, y, col, a } => phai_gpu::grove::Light::Px { x, y, col, a },
        }
    }

    /// Into the rows `y0..y1` held in `c` (`w` wide).
    fn draw(&self, c: &mut [Px], w: usize, y0: usize, y1: usize) {
        match *self {
            Mark::Disc { x: cx, y: cy, r, col, a, soft } => {
                let e = (r + soft).ceil() as i32;
                let (top, bottom) = ((cy as i32 - e).max(y0 as i32), (cy as i32 + e).min(y1 as i32 - 1));
                for y in top..=bottom {
                    // only as far as its light reaches on this row, on the screen
                    let far = r + soft * 0.5;
                    let up = (y as f32 + 0.5 - cy).powi(2);
                    let half = (far * far - up).max(0.0).sqrt().ceil() as i32 + 1;
                    let (from, to) = ((cx as i32 - half.min(e)).max(0), (cx as i32 + half.min(e) + 1).min(w as i32));
                    if from >= to {
                        continue;
                    }
                    let (one, start) = (1.0 / soft.max(0.5), (y as usize - y0) * w);
                    let light = [col[0] * a, col[1] * a, col[2] * a, 0.0];
                    for (i, p) in c[start + from as usize..start + to as usize].iter_mut().enumerate() {
                        let d = ((from as f32 + i as f32 + 0.5 - cx).powi(2) + up).sqrt();
                        let k = ((far - d) * one).clamp(0.0, 1.0);
                        *p = std::array::from_fn(|j| p[j] + light[j] * k);
                    }
                }
            }
            Mark::Px { x, y, col, a } => {
                if x >= 0 && (x as usize) < w && y >= y0 as i32 && y < y1 as i32 {
                    let p = &mut c[(y as usize - y0) * w + x as usize];
                    for k in 0..3 {
                        p[k] += col[k] * a;
                    }
                }
            }
        }
    }
}

/// The grove `wall` (`w` x `h`) frosted for the glass over it, fast enough for every frame of the
/// wind: blurred at a quarter of the size and enlarged smoothly, with a little of the sharp grove
/// in it so the bamboo keeps its grain (as lib.rs's wallpaper, made once).
pub fn frost(wall: &[u32], w: usize, h: usize) -> Vec<u32> {
    let (qw, qh) = ((w / 4).max(2), (h / 4).max(2));
    let mut small = vec![0u32; qw * qh];
    for y in 0..qh {
        for x in 0..qw {
            let mut acc = [0u32; 3];
            for dy in 0..4 {
                for dx in 0..4 {
                    let p = wall[((y * 4 + dy).min(h - 1)) * w + (x * 4 + dx).min(w - 1)];
                    acc[0] += (p >> 16) & 0xFF;
                    acc[1] += (p >> 8) & 0xFF;
                    acc[2] += p & 0xFF;
                }
            }
            small[y * qw + x] = (acc[0] / 16) << 16 | (acc[1] / 16) << 8 | acc[2] / 16;
        }
    }
    let small = crate::canvas::blur(&small, qw, qh, 4);
    let mut out = vec![0u32; w * h];
    // enlarged in bands of rows, one for each core
    let cores = cores();
    let band = h.div_ceil(cores).max(1);
    let job = |first: usize, out: &mut [u32]| {
        for (i, o) in out.chunks_mut(w).enumerate() {
            enlarge_row(wall, &small, w, qw, qh, first + i, o);
        }
    };
    if cores == 1 || w * h < 64 * 64 {
        job(0, &mut out);
    } else {
        std::thread::scope(|sc| {
            for (i, o) in out.chunks_mut(band * w).enumerate() {
                let job = &job;
                sc.spawn(move || job(i * band, o));
            }
        });
    }
    out
}

/// Screen beyond a part of the frost that its blur sees.
pub const FROST_ROUND: usize = 64;

/// The frost of one part of the screen (`x`, `y`, `pw`, `ph`), put into `out`, the whole screen's: what `frost` puts there, but for a
/// shade at most, at the cost of that part alone. The glass of the login page covers a tenth of the screen.
pub fn frost_part(wall: &[u32], w: usize, h: usize, part: (usize, usize, usize, usize), out: &mut [u32]) {
    let (x0, y0) = (part.0.min(w), part.1.min(h));
    let (x1, y1) = ((part.0 + part.2).min(w), (part.1 + part.3).min(h));
    if x0 >= x1 || y0 >= y1 || wall.len() < w * h || out.len() < w * h {
        return;
    }
    // with what is round it, from a multiple of 4 as the whole's quarter is
    let (left, top) = (x0.saturating_sub(FROST_ROUND) / 4 * 4, y0.saturating_sub(FROST_ROUND) / 4 * 4);
    let (right, bottom) = ((x1 + FROST_ROUND).min(w), (y1 + FROST_ROUND).min(h));
    let (bw, bh) = (right - left, bottom - top);
    let (qw, qh) = (bw.div_ceil(4).max(2), bh.div_ceil(4).max(2));
    let mut small = vec![0u32; qw * qh];
    for (y, row) in small.chunks_mut(qw).enumerate() {
        for (x, q) in row.iter_mut().enumerate() {
            let mut acc = [0u32; 3];
            for dy in 0..4 {
                for dx in 0..4 {
                    let p = wall[(top + y * 4 + dy).min(h - 1) * w + (left + x * 4 + dx).min(w - 1)];
                    acc[0] += (p >> 16) & 0xFF;
                    acc[1] += (p >> 8) & 0xFF;
                    acc[2] += p & 0xFF;
                }
            }
            *q = (acc[0] / 16) << 16 | (acc[1] / 16) << 8 | acc[2] / 16;
        }
    }
    let small = crate::canvas::blur(&small, qw, qh, 4);
    // eighths: a pixel's middle stands 1, 3, 5 or 7 of 8 between two of the quarter's
    let between = |n: usize, most: usize| {
        let e = (n * 2 + 1).saturating_sub(4).min((most - 1) * 8);
        (e / 8, (e / 8 + 1).min(most - 1), (e % 8) as u32)
    };
    for y in y0..y1 {
        let (a, b, ty) = between(y - top, qh);
        let (a, b) = (&small[a * qw..][..qw], &small[b * qw..][..qw]);
        for x in x0..x1 {
            let (l, r, tx) = between(x - left, qw);
            let p = wall[y * w + x];
            let ch = |sh: u32| {
                let g = |q: u32| (q >> sh) & 0xFF;
                let f = (g(a[l]) * (8 - tx) + g(a[r]) * tx) * (8 - ty) + (g(b[l]) * (8 - tx) + g(b[r]) * tx) * ty;
                (((p >> sh) & 0xFF) * 40 * 64 + f * 216) >> 14
            };
            out[y * w + x] = 0xFF00_0000 | ch(16) << 16 | ch(8) << 8 | ch(0);
        }
    }
}

/// Row `y` of the frost: the blurred quarter-size grove `small` enlarged smoothly, with 40 of 256
/// of the sharp grove in it.
fn enlarge_row(wall: &[u32], small: &[u32], w: usize, qw: usize, qh: usize, y: usize, out: &mut [u32]) {
    {
        let fy = ((y as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, (qh - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(qh - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, (qw - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(qw - 1);
            let p = wall[y * w + x];
            let ch = |sh: u32| {
                let g = |q: u32| ((q >> sh) & 0xFF) as f32;
                let top = g(small[y0 * qw + x0]) * (1.0 - tx) + g(small[y0 * qw + x1]) * tx;
                let bot = g(small[y1 * qw + x0]) * (1.0 - tx) + g(small[y1 * qw + x1]) * tx;
                let f = top * (1.0 - ty) + bot * ty;
                (((((p >> sh) & 0xFF) as f32) * 40.0 + f * 216.0) / 256.0) as u32
            };
            out[x] = 0xFF00_0000 | ch(16) << 16 | ch(8) << 8 | ch(0);
        }
    }
}

/// The light bubbles of the wind's grove: a fixed number (none is ever added; each, gone off the
/// top, comes back from below at a new place, size and pace), far ones small and sharp, near ones
/// large and soft, brighter and dimmer each its own way, now and then a small one a star of light.
fn bubbles(w: usize, h: usize, v: Wind, s: f32) -> Vec<Mark> {
    let (wf, hf) = (w as f32, h as f32);
    let mut marks = Vec::new();
    for i in 0..34u32 {
        let key = i * 13 + v.seed;
        // which time round it is: each round its own place, size and pace
        let start = hash(key) * 40.0;
        let life = 14.0 + 12.0 * hash(key + 1);
        let round = ((v.t + start) / life).floor();
        let k = key ^ (round as i64 as u32).wrapping_mul(0x9E37_79B9);
        let age = ((v.t + start) / life).fract();
        let (r1, r3, r4) = (hash(k + 2), hash(k + 3), hash(k + 4));
        let near = r3 * r3;
        let r = (3.0 + 30.0 * near) * s;
        let y = hf + r - age * (hf + 2.0 * r);
        let x0 = r1 * wf;
        let x = x0 + (noise(v.t / 5.0, k ^ 0x77) - 0.5) * 40.0 * s + v.strength * v.gust(x0 / wf, 0.0) * 60.0 * s * (0.5 + r3);
        // coming in and going out softly
        let fade = (age / 0.08).min(1.0) * ((1.0 - age) / 0.08).min(1.0);
        let tw = 0.55 + 0.45 * noise(v.t / (1.0 + r4), k ^ 0x99);
        let a = (0.05 + 0.07 * (1.0 - r3)) * tw * fade * v.strength;
        marks.push(Mark::Disc { x, y, r, col: rgb(190, 255, 205), a, soft: r * (0.25 + 0.5 * near) });
        // a star: a short flash on a small sharp one, at no set time
        if r3 < 0.5 {
            let f = noise(v.t * (0.9 + r4), k ^ 0x5A5);
            let flash = ((f - 0.86) / 0.14).clamp(0.0, 1.0).powi(2) * v.strength * fade;
            if flash > 0.02 {
                let len = (10.0 + 8.0 * r4) * s;
                let steps = len.ceil() as i32;
                for d in -steps..=steps {
                    let g = (-(d.abs() as f32) / (len * 0.3)).exp() * flash * 0.55;
                    marks.push(Mark::Px { x: (x + d as f32) as i32, y: y as i32, col: rgb(255, 255, 225), a: g });
                    if d != 0 {
                        marks.push(Mark::Px { x: x as i32, y: (y + d as f32) as i32, col: rgb(255, 255, 225), a: g });
                    }
                }
                marks.push(Mark::Disc { x, y, r: 2.2 * s, col: rgb(255, 255, 235), a: flash * 0.6, soft: 1.5 * s });
            }
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wind's own randomness: the same moment and seed, the same picture; another seed or a
    /// later moment, another; never the same after any whole period (no loop).
    #[test]
    fn the_wind_is_random_and_repeatable() {
        let mut g = Grove::new(160, 100, 0x5EED_0B5);
        let at = |g: &mut Grove, t: f32, seed: u32| g.frame(Wind { t, strength: 1.0, seed });
        let a = at(&mut g, 10.0, 7);
        assert_eq!(a, at(&mut g, 10.0, 7));
        assert_ne!(a, at(&mut g, 10.0, 8));
        assert_ne!(a, at(&mut g, 10.5, 7));
        // the gusts' strength over a minute: calm and gusts both, and no two minutes alike
        let w = Wind { t: 0.0, strength: 1.0, seed: 3 };
        let minute = |from: f32| (0..600).map(|i| Wind { t: from + i as f32 * 0.1, ..w }.gust(0.3, 0.0)).collect::<Vec<_>>();
        let m = minute(0.0);
        assert!(m.iter().any(|&g| g < 0.01) && m.iter().any(|&g| g > 0.3), "calm and gusts");
        for later in [60.0, 120.0, 600.0, 3600.0] {
            assert_ne!(m, minute(later));
        }
        // far on, the numbers still sensible
        assert!(at(&mut g, 1.0e6, 7).len() == 160 * 100);
    }

    /// No wind (or one that is nothing, or not a number) is the still grove, the wallpaper.
    #[test]
    fn still_is_the_wallpaper() {
        // one colour named: another test may set the process's look meanwhile
        let tint = phai_surface::look::Tint::new(150.0, 1.0, false);
        let mut g = Grove::new_tinted(120, 80, 1, tint);
        let still = g.still();
        assert_eq!(still, grove_in(120, 80, 1, tint));
        assert_eq!(g.frame(Wind { t: 5.0, strength: 0.0, seed: 1 }), still);
        assert_eq!(g.frame(Wind { t: f32::NAN, strength: 1.0, seed: 1 }), still);
        assert_eq!(g.frame(Wind { t: 5.0, strength: f32::INFINITY, seed: 1 }), still);
        // and a frame in the wind is not
        assert_ne!(g.frame(Wind { t: 5.0, strength: 1.0, seed: 1 }), still);
    }

    /// The foot of the grove stays where it stands; its tops move.
    #[test]
    fn the_foot_stays() {
        let (w, h) = (200, 160);
        let mut g = Grove::new(w, h, 0x5EED_0B5);
        let still = g.still();
        let mut moved = (0usize, 0usize);
        for t in [3.0, 11.0, 29.0, 47.0] {
            let f = g.frame(Wind { t, strength: 1.0, seed: 2 });
            let diff = |rows: std::ops::Range<usize>| rows.flat_map(|y| (0..w).map(move |x| y * w + x)).filter(|&i| f[i] != still[i]).count();
            moved.0 += diff(0..h / 4);
            moved.1 += diff(h - 2..h);
        }
        assert!(moved.0 > moved.1 * 3, "{moved:?}");
    }

    /// A frame into the memory of another is the frame made anew.
    #[test]
    fn a_frame_goes_into_what_was_there() {
        let mut g = Grove::new(203, 117, 0x5EED_0B5);
        let wind = |t| Wind { t, strength: 1.0, seed: 5 };
        let mut kept = vec![0xFFFF_FFFF; 7];
        for t in [2.0, 9.0] {
            g.frame_into(wind(t), &mut kept);
            assert_eq!(kept, g.frame(wind(t)));
        }
    }

    /// Eight at a time gives what one by one does, at any length.
    #[test]
    fn a_row_is_finished_the_same_at_any_length() {
        let row: Vec<Px> = (0..45).map(|i| [i as f32 * 7.3 - 20.0, 300.0 - i as f32 * 4.1, (i * i % 256) as f32, 0.0]).collect();
        let edges: Vec<u8> = (0..45).map(|i| (i * 37 % 256) as u8).collect();
        let mist = rgb(8, 28, 18);
        let mut alone = vec![0; 45];
        for i in 0..45 {
            finish_row(&mut alone[i..=i], &row[i..=i], &edges[i..=i], mist, 0.31);
        }
        for n in 0..45 {
            let mut all = vec![0; n];
            finish_row(&mut all, &row[..n], &edges[..n], mist, 0.31);
            assert_eq!(all, alone[..n], "{n}");
        }
    }

    /// How long a frame takes on one thread, the grove and its frost (the login page on a machine with no graphics card for it), in the
    /// grove's own green and in another theme's colour:
    /// `cargo test -p phai-display --lib --config profile.dev.package.phai-display.opt-level=3 --config profile.dev.package.phai-theme.opt-level=3 how_fast -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn how_fast() {
        for (w, h) in [(1366, 768), (2560, 1440)] {
            for tint in [phai_surface::look::Tint::NONE, phai_surface::look::Tint::new(210.0, 0.8, false), phai_surface::look::Tint::new(150.0, 1.0, true)] {
                println!("{w}x{h}, a theme's colour: {}, light: {}", !tint.is_none(), tint.is_light());
                a_frame_takes(w, h, tint);
            }
        }
    }

    fn a_frame_takes(w: usize, h: usize, tint: phai_surface::look::Tint) {
        let mut g = Grove::new_tinted(w, h, 0x5EED_0B5, tint);
        let mut took = [Vec::new(), Vec::new(), Vec::new()];
        let mut out = vec![0; w * h];
        for i in 0..24 {
            let t = std::time::Instant::now();
            let f = g.compose_in(Some(Wind { t: 40.0 + i as f32 / 3.0, strength: 1.0, seed: 7 }), 1);
            took[0].push(t.elapsed().as_secs_f32() * 1000.0);
            let t = std::time::Instant::now();
            std::hint::black_box(frost(&f, w, h));
            took[1].push(t.elapsed().as_secs_f32() * 1000.0);
            let t = std::time::Instant::now();
            frost_part(&f, w, h, (473, 299, 420, 250), &mut out);
            took[2].push(t.elapsed().as_secs_f32() * 1000.0);
        }
        for (what, t) in ["grove, one thread", "frost, all threads", "frost of the card alone, one thread"].iter().zip(&mut took) {
            t.sort_by(f32::total_cmp);
            println!("{what}: {:.1} ms in the middle, {:.1} to {:.1}", t[12], t[0], t[23]);
        }
    }

    /// Drawn in bands on many cores, the very picture drawn in one thread (lights, glints and
    /// bubbles crossing a band's edge included).
    /// The graphics card lays the grove as the CPU does: still and in the wind, at moments far
    /// apart, the same picture to a step of 255 in nearly every pixel (none further than 2). Without
    /// a card: nothing to compare here.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_card_draws_the_cpus_grove() {
        for (w, h) in [(320, 200), (1280, 800), (333, 217)] {
            let mut g = Grove::new(w, h, 0x0B5);
            let Some(mut card) = g.on_card() else {
                eprintln!("no graphics card: the CPU's grove stands");
                return;
            };
            for t in [0.0, 3.7, 11.2, 95.5] {
                let wind = Wind { t, strength: if t == 0.0 { 0.0 } else { 1.0 }, seed: 0x0B5 };
                let cpu = if t == 0.0 { g.compose_in(None, 1) } else { g.compose_in(Some(wind), 1) };
                let gpu = g.frame_on(&mut card, wind).expect("drawn by the card");
                assert_eq!(gpu.len(), cpu.len());
                let (mut off, mut worst, mut sum) = (0usize, 0i32, 0i64);
                for (a, b) in cpu.iter().zip(&gpu) {
                    let d = (0..3).map(|k| (((a >> (k * 8)) & 0xFF) as i32 - ((b >> (k * 8)) & 0xFF) as i32).abs()).max().unwrap();
                    off += (d > 1) as usize;
                    worst = worst.max(d);
                    sum += d as i64;
                }
                let n = cpu.len();
                eprintln!("{w}x{h} t {t}: {off} pixels over 1 apart, the worst {worst}, mean {:.4}", sum as f64 / n as f64);
                assert!(worst <= 2 && off * 1000 <= n, "{w}x{h} t {t}: {off} of {n} pixels apart, the worst {worst}");
            }
            // the login card's frost by the card: the processor's frost of the same picture, to the
            // step (one in a few pixels where a float rounds the other way), and the time of each
            // timed warm: the frost's passes are made the first time it is asked for; the least of 5
            let wind = Wind { t: 11.2, strength: 1.0, seed: 0x0B5 };
            let (mut grove, mut by_card) = g.frame_frosted_on(&mut card, wind).expect("frosted by the card");
            let (mut on_card, mut plain, mut by_cpu) = (std::time::Duration::MAX, std::time::Duration::MAX, std::time::Duration::MAX);
            for _ in 0..5 {
                let started = std::time::Instant::now();
                (grove, by_card) = g.frame_frosted_on(&mut card, wind).expect("frosted by the card");
                on_card = on_card.min(started.elapsed());
                let started = std::time::Instant::now();
                g.frame_on(&mut card, wind).expect("drawn");
                plain = plain.min(started.elapsed());
                let started = std::time::Instant::now();
                std::hint::black_box(frost(&grove, w, h));
                by_cpu = by_cpu.min(started.elapsed());
            }
            let cpu = frost(&grove, w, h);
            eprintln!("{w}x{h}: the grove on the card {plain:?}; with its frost {on_card:?}; the grove on the card and the frost by the processor {:?}", plain + by_cpu);
            let worst = cpu.iter().zip(&by_card).map(|(a, b)| (0..4).map(|k| ((a >> (k * 8)) & 0xFF).abs_diff((b >> (k * 8)) & 0xFF)).max().unwrap()).max().unwrap();
            let same = cpu.iter().zip(&by_card).filter(|(a, b)| a == b).count();
            eprintln!("{w}x{h} frost: {same} of {} the same, the worst {worst}; the grove and its frost on the card {on_card:?}, the frost alone by the processor {by_cpu:?}", cpu.len());
            assert!(worst <= 1, "{w}x{h}: the card's frost {worst} steps from the processor's");
        }
    }

    #[test]
    fn bands_draw_the_same() {
        let mut g = Grove::new(300, 211, 0x5EED_0B5);
        for t in [2.0, 17.0, 41.5] {
            let v = Some(Wind { t, strength: 1.0, seed: 5 });
            let one = g.compose_in(v, 1);
            for cores in [2, 3, 7, 8] {
                assert_eq!(one, g.compose_in(v, cores), "{cores} cores at {t}");
            }
        }
    }

    /// A part of the frost is the whole's there, but for a shade; nothing beside it is touched; a part off the screen is none.
    #[test]
    fn a_part_of_the_frost() {
        let (w, h) = (401, 303);
        let wall = Grove::new(w, h, 5).still();
        let whole = frost(&wall, w, h);
        for part in [(150, 100, 90, 60), (0, 0, 40, 303), (380, 290, 100, 100), (7, 201, 394, 3)] {
            let mut out = vec![7u32; w * h];
            frost_part(&wall, w, h, part, &mut out);
            for (i, (&a, &b)) in out.iter().zip(&whole).enumerate() {
                let (x, y) = (i % w, i / w);
                if x >= part.0 && x < part.0 + part.2 && y >= part.1 && y < part.1 + part.3 {
                    for sh in [0, 8, 16] {
                        assert!(((a >> sh) & 255).abs_diff((b >> sh) & 255) <= 3, "{part:?} at {x}, {y}: {a:08x} {b:08x}");
                    }
                } else {
                    assert_eq!(a, 7, "{part:?}: {x}, {y} touched");
                }
            }
        }
        let mut out = vec![7u32; w * h];
        for part in [(500, 0, 10, 10), (0, 303, 10, 10), (3, 3, 0, 9)] {
            frost_part(&wall, w, h, part, &mut out);
        }
        assert!(out.iter().all(|&p| p == 7));
    }

    /// Tiny and odd sizes draw without a panic.
    #[test]
    fn odd_sizes() {
        for (w, h) in [(1, 1), (2, 900), (900, 2), (3, 3)] {
            let mut g = Grove::new(w, h, 9);
            assert_eq!(g.frame(Wind { t: 1.0, strength: 1.0, seed: 0 }).len(), w * h);
            assert_eq!(frost(&g.still(), w, h).len(), w * h);
        }
    }
}

#[cfg(test)]
mod desk_tests {
    /// The lake changes nothing above its first moving row: what the desktop does not draw again is right.
    #[test]
    fn the_lake_moves_below_its_shore_only() {
        let l = crate::lake::Lake::new(320, 200);
        let (a, b) = (l.frame(0.0), l.frame(3.0));
        let top = l.top();
        assert!(a[..top * 320] == b[..top * 320]);
        assert!(top == 0 || top > 80, "{top}");
        assert!(a[top * 320..] != b[top * 320..], "and moves there");
    }
}
