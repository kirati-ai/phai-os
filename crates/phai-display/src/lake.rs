//! The wallpaper Phai OS comes with (the owner, 2026-12-22: "เปลี่ยนภาพ bg เป็นภาพอื่นซิ", then
//! "พระจันทร์ทะเลสาบ", and of the first, flat one "ถ้ามันเสมือนจริงมากกว่นี้น่าจะดี"): the moon over a still lake,
//! by a light look the same place in the morning.
//!
//! The picture is Phai's own, made ahead by `examples/lake_render.rs` (mountains, clouds, the moon's face
//! and the water worked out ray by ray: minutes of work) and kept in assets/wallpaper at 2560x1600; a
//! screen gets it at its own size, in the theme's colour. [`Lake::drawn`] is the simple one drawn in a
//! moment at any size: the boot screen's blurred ground, and what is there should the file not read.
//!
//! [`Lake::still`] is the wallpaper; [`Lake::frame`] the login page's: the water moves, everything above
//! it stays.

use phai_surface::look::{Tint, Wallpaper};
use std::sync::{Arc, Mutex};

pub(crate) type Rgb = [f32; 3];

/// Where the water begins, and the moon's middle (of the height; of the width and the height).
const SHORE: f32 = 0.64;
const MOON: (f32, f32) = (0.70, 0.25);
const MOON_R: f32 = 0.065;
/// The picture was composed at this height: lengths in its pixels are turned by `h / DESIGN`.
const DESIGN: f32 = 1200.0;
/// Samples of a mountain's edge across the screen.
const EDGE: usize = 1920;
const RIDGES: usize = 4;

/// The Mersenne Twister (Matsumoto and Nishimura, 1998): the mountains are its numbers.
struct Twister {
    s: [u32; 624],
    i: usize,
}

impl Twister {
    fn new(seed: u32) -> Twister {
        let mut s = [seed; 624];
        for i in 1..624 {
            s[i] = 1_812_433_253u32.wrapping_mul(s[i - 1] ^ (s[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Twister { s, i: 624 }
    }

    fn word(&mut self) -> u32 {
        if self.i == 624 {
            for k in 0..624 {
                let y = (self.s[k] & 0x8000_0000) | (self.s[(k + 1) % 624] & 0x7fff_ffff);
                self.s[k] = self.s[(k + 397) % 624] ^ (y >> 1) ^ if y & 1 == 1 { 0x9908_b0df } else { 0 };
            }
            self.i = 0;
        }
        let mut y = self.s[self.i];
        self.i += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// 0 to 1, of 53 bits.
    fn next(&mut self) -> f32 {
        let (a, b) = ((self.word() >> 5) as f64, (self.word() >> 6) as f64);
        ((a * 67_108_864.0 + b) / 9_007_199_254_740_992.0) as f32
    }

    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

/// A line that wanders: seven octaves, each half as high and twice as fine, at [`EDGE`] places.
fn wander(seed: u32, base: f32) -> Vec<f32> {
    let mut r = Twister::new(seed);
    let mut out = vec![0.0f32; EDGE];
    let mut a = 1.0;
    for o in 0..7 {
        let k = (base * (1u32 << o) as f32) as usize + 2;
        let p: Vec<f32> = (0..k + 3).map(|_| r.next() * 2.0 - 1.0).collect();
        for (i, y) in out.iter_mut().enumerate() {
            let t = i as f32 / (EDGE - 1) as f32 * k as f32;
            let j = t as usize;
            let f = t - j as f32;
            let f = f * f * (3.0 - 2.0 * f);
            *y += a * (p[j] * (1.0 - f) + p[j + 1] * f);
        }
        a *= 0.5;
    }
    out
}

/// `e` softened over a wide bell, its ends held.
fn soften(e: &[f32]) -> Vec<f32> {
    const R: i32 = 150;
    let bell: Vec<f32> = (-R..=R).map(|i| 0.5 + 0.5 * (std::f32::consts::PI * i as f32 / R as f32).cos()).collect();
    let sum: f32 = bell.iter().sum();
    (0..e.len() as i32).map(|x| bell.iter().zip(-R..=R).map(|(b, d)| b * e[(x + d).clamp(0, e.len() as i32 - 1) as usize]).sum::<f32>() / sum).collect()
}

pub(crate) struct Ridge {
    /// Its edge, and the same softened (the mist lies by it), of the height.
    edge: Vec<f32>,
    soft: Vec<f32>,
    colour: Rgb,
    mist: f32,
}

struct Culm {
    x: f32,
    lean: f32,
    /// In the design's pixels.
    width: f32,
    seg: f32,
    phase: f32,
}

struct Leaf {
    x: f32,
    y: f32,
    side: f32,
    cos: f32,
    sin: f32,
    len: f32,
    shade: f32,
}

struct Star {
    x: i32,
    y: i32,
    light: f32,
    turn: f32,
    pace: f32,
}

/// The colours of the night and of the morning.
pub(crate) struct Hours {
    pub sky: [Rgb; 4],
    pub halo: Rgb,
    pub halo_light: f32,
    pub orb: Rgb,
    pub far: Rgb,
    pub near: Rgb,
    pub mist: Rgb,
    pub water: (f32, Rgb),
    pub shore: Rgb,
    pub road: Rgb,
    pub culm: (Rgb, Rgb),
    pub leaf: Rgb,
    pub edges: f32,
    /// Its own hue in degrees: a theme turns it from here.
    pub hue: f32,
}

const NIGHT: Hours = Hours {
    sky: [[3.0, 12.0, 24.0], [8.0, 38.0, 52.0], [26.0, 92.0, 92.0], [26.0, 92.0, 92.0]],
    halo: [120.0, 210.0, 200.0],
    halo_light: 0.55,
    orb: [222.0, 232.0, 220.0],
    far: [28.0, 84.0, 88.0],
    near: [5.0, 28.0, 34.0],
    mist: [60.0, 140.0, 136.0],
    water: (0.72, [2.0, 16.0, 20.0]),
    shore: [31.0, 60.0, 56.0],
    road: [110.0, 150.0, 135.0],
    culm: ([2.0, 16.0, 16.0], [44.0, 112.0, 92.0]),
    leaf: [3.0, 24.0, 22.0],
    edges: 0.35,
    hue: 185.0,
};

const MORNING: Hours = Hours {
    sky: [[178.0, 214.0, 208.0], [206.0, 230.0, 218.0], [240.0, 243.0, 226.0], [240.0, 243.0, 226.0]],
    halo: [255.0, 246.0, 214.0],
    halo_light: 0.10,
    orb: [255.0, 253.0, 240.0],
    far: [178.0, 208.0, 200.0],
    near: [104.0, 150.0, 140.0],
    mist: [228.0, 238.0, 226.0],
    water: (0.90, [12.0, 18.0, 16.0]),
    shore: [20.0, 18.0, 14.0],
    road: [40.0, 34.0, 20.0],
    culm: ([70.0, 112.0, 78.0], [164.0, 200.0, 132.0]),
    leaf: [82.0, 128.0, 92.0],
    edges: 0.06,
    hue: 158.0,
};

pub(crate) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

pub(crate) fn plus(a: &mut Rgb, b: Rgb, k: f32) {
    for (a, b) in a.iter_mut().zip(b) {
        *a += b * k;
    }
}

pub(crate) fn px(c: Rgb) -> u32 {
    let b = |v: f32| v.clamp(0.0, 255.0) as u32;
    b(c[0]) << 16 | b(c[1]) << 8 | b(c[2])
}

/// A little unevenness, -0.5 to 0.5, always the same at a place: a slow gradient shows no bands.
pub(crate) fn grain(x: usize, y: usize) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((n ^ (n >> 13)) & 0xFFFF) as f32 / 65535.0 - 0.5
}

/// `f` run on `px`'s rows in bands on every core (at most eight): the first row's number and its pixels.
pub(crate) fn bands(px: &mut [u32], w: usize, f: impl Fn(usize, &mut [u32]) + Sync) {
    if w == 0 || px.is_empty() {
        return;
    }
    let h = px.len() / w;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    // many short bands dealt out in turn: the water costs more than the sky
    let rows = h.div_ceil(cores * 4).max(1);
    let next = Mutex::new(px.chunks_mut(rows * w).enumerate());
    std::thread::scope(|sc| {
        for _ in 0..cores {
            sc.spawn(|| loop {
                let Some((i, band)) = next.lock().unwrap_or_else(|e| e.into_inner()).next() else { return };
                f(i * rows, band);
            });
        }
    });
}

/// The lake drawn once; [`Lake::frame`] lays the moving light over it.
pub struct Lake {
    w: usize,
    h: usize,
    /// All that stays, in the lake's own colours, and (in another look) turned to the look's.
    base: Vec<u32>,
    tinted: Option<Vec<u32>>,
    stars: Vec<Star>,
    tint: Tint,
    hours: &'static Hours,
    /// The row the water begins at when this is the picture made ahead; None: the drawn one.
    water: Option<f32>,
}

const REAL_NIGHT: &[u8] = include_bytes!("../../../assets/wallpaper/lake-night.jpg");
const REAL_MORNING: &[u8] = include_bytes!("../../../assets/wallpaper/lake-morning.jpg");
/// Where the water begins in the pictures made ahead, of the height.
const REAL_SHORE: f32 = 0.612;
/// Their hues in degrees.
const REAL_HUE: (f32, f32) = (195.0, 190.0);
/// A picture this wide or less is made from the small copy: the settings ask for a dozen at once.
const SMALL: usize = 320;

fn read(light: bool) -> Option<phai_image::Image> {
    phai_image::decode(if light { REAL_MORNING } else { REAL_NIGHT }).ok()
}

/// The picture made ahead at `w` x `h`, the whole screen covered, and the row its water begins at.
fn real(w: usize, h: usize, light: bool) -> Option<(Vec<u32>, f32)> {
    static LITTLE: [std::sync::OnceLock<Option<phai_image::Image>>; 2] = [const { std::sync::OnceLock::new() }; 2];
    let lay = |img: &phai_image::Image| {
        let k = (w as f32 / img.width as f32).max(h as f32 / img.height as f32);
        let shore = h as f32 / 2.0 + (REAL_SHORE - 0.5) * img.height as f32 * k;
        (crate::personalize::place(img, w, h, phai_surface::look::Fit::Fill, 0), shore)
    };
    if w <= SMALL && h <= SMALL * 5 / 8 {
        return LITTLE[light as usize].get_or_init(|| read(light).map(|i| phai_image::resize(&i, SMALL, SMALL * 5 / 8))).as_ref().map(lay);
    }
    read(light).as_ref().map(lay)
}

/// `n` mountains one before another, the first `far`, the last `near`: from `top` of the height down by `down`.
pub(crate) fn ridges(seed: u32, n: usize, top: f32, down: f32, mist: f32, hours: &Hours) -> Vec<Ridge> {
    (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1).max(1) as f32;
            let (y, amp) = (top + down * t.powf(1.15), 0.10 - 0.03 * t);
            let edge: Vec<f32> = wander(seed + i as u32, 2.2 + 1.3 * i as f32).into_iter().map(|n| y + n * amp).collect();
            Ridge { soft: soften(&edge), edge, colour: mix(hours.far, hours.near, t), mist: mist * (1.0 - t * 0.75) }
        })
        .collect()
}

/// What the picture is made of, at a size.
pub(crate) struct Place<'a> {
    pub w: f32,
    pub h: f32,
    s: f32,
    hours: &'a Hours,
    ridges: Vec<Ridge>,
    culms: Vec<Culm>,
    leaves: Vec<Leaf>,
}

impl<'a> Place<'a> {
    fn new(w: usize, h: usize, hours: &'a Hours) -> Place<'a> {
        Place::with(w, h, hours, ridges(31, RIDGES, 0.40, 0.20, 0.55, hours), 9, &[(0.04, 54.0, 0.03), (0.12, 30.0, -0.015), (0.17, 18.0, 0.02)])
    }

    /// `culms`: where each stands (of the width), its width in the design's pixels, how it leans.
    pub fn with(w: usize, h: usize, hours: &'a Hours, ridges: Vec<Ridge>, seed: u32, culms: &[(f32, f32, f32)]) -> Place<'a> {
        let mut r = Twister::new(seed);
        let culms: Vec<Culm> = culms
            .iter()
            .map(|&(x, width, lean)| {
                let seg = r.range(0.17, 0.22);
                Culm { x, width, lean, seg, phase: r.next() * seg }
            })
            .collect();
        let (wf, hf) = (w as f32, h as f32);
        let s = hf / DESIGN;
        let mut leaves = Vec::new();
        for c in &culms {
            for _ in 0..5 {
                let y = r.next() * 0.9;
                let x = (c.x + c.lean * (y - 0.5)) * wf;
                let side = if r.next() < 0.5 { -1.0 } else { 1.0 };
                for j in 0..3 + (r.next() * 3.0) as usize {
                    let a = 0.25 + 0.28 * j as f32 + r.next() * 0.15;
                    leaves.push(Leaf { x, y: y * hf, side, cos: a.cos(), sin: a.sin(), len: r.range(90.0, 190.0) * s, shade: r.range(0.67, 1.0) });
                }
            }
        }
        Place { w: wf, h: hf, s, hours, ridges, culms, leaves }
    }

    fn at(e: &[f32], u: f32) -> f32 {
        let t = u.clamp(0.0, 1.0) * (EDGE - 1) as f32;
        let i = (t as usize).min(EDGE - 2);
        e[i] + (e[i + 1] - e[i]) * (t - i as f32)
    }

    fn moon_far(&self, x: f32, y: f32) -> f32 {
        ((x - MOON.0 * self.w).powi(2) + (y - MOON.1 * self.h).powi(2)).sqrt()
    }

    /// Above the water, `x` and `y` in pixels: the sky, the moon (left out of the water's picture: its
    /// road is drawn there) and the mountains, their edges `soft` pixels wide.
    fn above(&self, x: f32, y: f32, moon: bool, soft: f32) -> Rgb {
        let v = y / self.h;
        let t = |a: f32, b: f32| ((v - a) / (b - a)).clamp(0.0, 1.0);
        let k = &self.hours.sky;
        let mut c = if v < 0.35 { mix(k[0], k[1], t(0.0, 0.35)) } else { mix(k[1], k[2], t(0.35, 0.6)) };
        let d = self.moon_far(x, y);
        plus(&mut c, self.hours.halo, (-(d / (0.32 * self.h)).powi(2) * 2.5).exp() * self.hours.halo_light);
        if moon {
            let m = (MOON_R * self.h - d + 0.5).clamp(0.0, 1.0);
            if m > 0.0 {
                // its seas: a few soft waves
                let (a, b) = ((x / self.h - 0.3) * 60.0, v * 60.0);
                let seas = (a + 1.7 * (b * 0.8).sin()).sin() * (b * 0.9 + (a * 0.6).cos()).cos();
                let mut orb = self.hours.orb;
                if self.hours.orb[0] < 240.0 {
                    plus(&mut orb, [1.0, 0.85, 0.75], seas * 7.0);
                }
                c = mix(c, orb, m);
            }
        }
        self.mountains(c, x, y, soft)
    }

    /// The mountains over `c`.
    pub fn mountains(&self, mut c: Rgb, x: f32, y: f32, soft: f32) -> Rgb {
        let (u, v) = (x / self.w, y / self.h);
        for r in &self.ridges {
            let e = Self::at(&r.edge, u);
            let m = ((v - e) * self.h / soft + 0.5).clamp(0.0, 1.0);
            if m > 0.0 {
                let deep = ((v - Self::at(&r.soft, u) + 0.03) / 0.19).clamp(0.0, 1.0) * r.mist;
                c = mix(c, mix(r.colour, self.hours.mist, deep), m);
            }
        }
        c
    }

    fn water(&self, x: f32, y: f32) -> Rgb {
        // in the design's pixels under the shore
        let k = (y - SHORE * self.h) / self.s;
        let sway = (k * 0.55 + (k * 0.13).sin() * 3.0).sin() * (1.0 + k * 0.03) * self.s;
        let from = (SHORE * self.h - k * 0.92 * self.s).max(0.0);
        let mut c = self.above((x - sway).clamp(0.0, self.w - 1.0), from, false, 5.0 * self.s.max(0.3));
        let (keep, own) = self.hours.water;
        c = [c[0] * keep, c[1] * keep, c[2] * keep];
        plus(&mut c, own, 1.0);
        c
    }

    /// The culms over `c`.
    pub fn bamboo(&self, x: f32, y: f32, mut c: Rgb) -> Rgb {
        let v = y / self.h;
        let (dark, lit) = self.hours.culm;
        for b in &self.culms {
            let half = b.width * self.s / 2.0;
            let far = x - (b.x + b.lean * (v - 0.5)) * self.w;
            let m = (half - far.abs() + 0.5).clamp(0.0, 1.0);
            if m <= 0.0 {
                continue;
            }
            let d = (far / half).clamp(-1.0, 1.0);
            let round = (1.0 - d * d).sqrt();
            let side = 0.55 - 0.55 * d;
            let k = ((v + b.phase) / b.seg).fract();
            let node = (-((k - 0.5) * b.seg * DESIGN / 3.0).powi(2)).exp();
            let band = (-((k - 0.515) * b.seg * DESIGN / 9.0).powi(2)).exp();
            let mut col = [dark[0] * (0.4 + 0.6 * round), dark[1] * (0.4 + 0.6 * round), dark[2] * (0.4 + 0.6 * round)];
            plus(&mut col, [lit[0] - dark[0], lit[1] - dark[1], lit[2] - dark[2]], side * side * round);
            col = [col[0] * (1.0 - 0.55 * node), col[1] * (1.0 - 0.55 * node), col[2] * (1.0 - 0.55 * node)];
            plus(&mut col, lit, 0.35 * band * (1.0 - node) * side);
            c = mix(c, col, m);
        }
        c
    }

    /// How much of a leaf is at each pixel of row `y`, laid into `row` (the strongest there wins).
    pub fn leaves(&self, y: f32, row: &mut [f32]) {
        for l in &self.leaves {
            let dy = y - l.y;
            if dy < -0.2 * l.len || dy > 1.15 * l.len {
                continue;
            }
            let (a, b) = if l.side > 0.0 { (l.x - 0.2 * l.len, l.x + l.len) } else { (l.x - l.len, l.x + 0.2 * l.len) };
            for (x, m) in row.iter_mut().enumerate().take((b.max(0.0) as usize + 1).min(self.w as usize)).skip(a.max(0.0) as usize) {
                let dx = (x as f32 + 0.5 - l.x) * l.side;
                let (along, across) = (dx * l.cos + dy * l.sin, dy * l.cos - dx * l.sin);
                if along <= 0.0 || along >= l.len {
                    continue;
                }
                // the leaf's own curve: widest near its stem, hanging a little at its tip
                let t = ((0.5776 + 0.96 * along / l.len).sqrt() - 0.76) / 0.48;
                let half = 2.0 * t * (1.0 - t) * 0.085 * l.len;
                let here = (half - (across - t * t * 0.08 * l.len * l.cos).abs() + 0.5).clamp(0.0, 1.0) * l.shade;
                *m = m.max(here);
            }
        }
    }

    pub fn edges(&self, x: f32, y: f32) -> f32 {
        1.0 - self.hours.edges * (((x / self.w - 0.5).powi(2) + (y / self.h - 0.5).powi(2)) * 1.7).min(1.0)
    }

    /// The moon's road on the water at `t` seconds: how bright, and the edges' darkening with it.
    fn road(&self, x: f32, y: f32, t: f32) -> f32 {
        let k = (y - SHORE * self.h) / self.s;
        let far = (x - MOON.0 * self.w) / self.s;
        let wide = (-(far / (30.0 + k * 0.42)).powi(2)).exp() * (-k / 260.0).exp();
        if wide < 0.004 {
            return 0.0;
        }
        let wave = (k * 0.8 - t * 1.7 + (far * 0.03 + k * 0.2 + t * 0.6).sin() * 2.0).sin();
        wide * ((wave - 0.1) / 0.3).clamp(0.0, 1.0) * self.edges(x, y)
    }
}

impl Lake {
    /// The lake at `w` x `h` in the person's look now.
    pub fn new(w: usize, h: usize) -> Lake {
        Lake::new_tinted(w, h, crate::personalize::tint())
    }

    /// [`Lake::new`] in the colour of `tint` (a theme's tile shows its own).
    pub fn new_tinted(w: usize, h: usize, tint: Tint) -> Lake {
        let light = tint.is_light();
        let Some((mut base, water)) = real(w, h, light) else { return Lake::drawn(w, h, tint) };
        let tint = tint.from_hue(if light { REAL_HUE.1 } else { REAL_HUE.0 });
        if !tint.is_none() {
            bands(&mut base, w, |_, b| b.iter_mut().for_each(|p| *p = tint.turn_px(*p)));
        }
        Lake { w, h, base, tinted: None, stars: vec![], tint, hours: if light { &MORNING } else { &NIGHT }, water: Some(water) }
    }

    /// The simple lake, drawn in a moment.
    pub fn drawn(w: usize, h: usize, tint: Tint) -> Lake {
        let hours = if tint.is_light() { &MORNING } else { &NIGHT };
        let tint = tint.from_hue(hours.hue);
        let p = Place::new(w, h, hours);
        let mut base = vec![0u32; w * h];
        let shore = SHORE * p.h;
        bands(&mut base, w, |first, band| {
            let mut leaves = vec![0.0f32; w];
            for (i, row) in band.chunks_mut(w).enumerate() {
                let y = (first + i) as f32 + 0.5;
                leaves.fill(0.0);
                p.leaves(y, &mut leaves);
                let mist = (-(((y / p.h) - SHORE) / 0.022).powi(2)).exp();
                for (x, out) in row.iter_mut().enumerate() {
                    let xf = x as f32 + 0.5;
                    let mut c = if y < shore { p.above(xf, y, true, 1.5) } else { p.water(xf, y) };
                    plus(&mut c, hours.shore, mist);
                    c = p.bamboo(xf, y, c);
                    c = mix(c, hours.leaf, leaves[x]);
                    let (e, g) = (p.edges(xf, y), grain(x, first + i) * 3.0);
                    *out = px([c[0] * e + g, c[1] * e + g, c[2] * e + g]);
                }
            }
        });
        // the stars that are seen: none by day, on the moon, on a mountain or behind the bamboo
        let mut stars = Vec::new();
        if !tint.is_light() {
            let mut r = Twister::new(3);
            // a small picture has fewer, or it would be all stars
            for _ in 0..(520.0 * (p.s / 0.6).min(1.0)) as usize {
                let (x, y, l) = (r.next() * p.w, r.next() * p.h * 0.5, r.next().powi(3));
                let (turn, pace) = (r.next() * std::f32::consts::TAU, r.range(0.5, 1.9));
                let clear = p.moon_far(x, y) > (MOON_R + 0.02) * p.h && p.ridges.iter().all(|e| y / p.h < Place::at(&e.edge, x / p.w) - 0.004) && x > 0.23 * p.w;
                if clear && l > 0.02 {
                    stars.push(Star { x: x as i32, y: y as i32, light: l, turn, pace });
                }
            }
        }
        let tinted = (!tint.is_none()).then(|| {
            let mut t = base.clone();
            bands(&mut t, w, |_, b| b.iter_mut().for_each(|p| *p = tint.turn_px(*p)));
            t
        });
        Lake { w, h, base, tinted, stars, tint, hours, water: None }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// The wallpaper.
    pub fn still(&self) -> Vec<u32> {
        self.frame(0.0)
    }

    /// The water of the picture made ahead, `t` seconds on: each row sways a little, more toward us.
    fn ripple(&self, out: &mut [u32], water: f32, t: f32) {
        let (w, s) = (self.w, self.h as f32 / DESIGN);
        let first = (water.max(0.0) as usize + 1).min(self.h);
        if t == 0.0 {
            return;
        }
        bands(&mut out[first * w..], w, |at, band| {
            for (i, row) in band.chunks_mut(w).enumerate() {
                let y = first + at + i;
                let k = (y as f32 - water) / s;
                let sway = |t: f32| (k * 0.42 + (k * 0.11 + t * 0.35).sin() * 2.6 - t * 1.5).sin();
                let by = (sway(t) - sway(0.0)) * (0.3 + k * 0.012).min(5.0) * s;
                let (whole, part) = (by.floor() as i32, ((by - by.floor()) * 256.0) as u32);
                sway_row(row, &self.base[y * w..(y + 1) * w], whole, part);
            }
        });
    }

    /// The first row that moves: the water of the picture made ahead (the drawn one's stars move too).
    pub fn top(&self) -> usize {
        self.water.map_or(0, |w| (w.max(0.0) as usize + 1).min(self.h))
    }

    /// The lake `t` seconds later: 0 is the wallpaper itself.
    pub fn frame(&self, t: f32) -> Vec<u32> {
        let mut out = Vec::new();
        self.frame_into(t, &mut out);
        out
    }

    /// [`Lake::frame`] into `out`: empty, or an earlier frame of this same lake, whose sky is then left as it is (only the water moves).
    pub fn frame_into(&self, t: f32, out: &mut Vec<u32>) {
        let (w, h) = (self.w, self.h);
        if self.water.is_none() || t == 0.0 || out.len() != w * h {
            out.clear();
            out.extend_from_slice(self.tinted.as_ref().unwrap_or(&self.base));
        }
        if w == 0 || h == 0 {
            return;
        }
        if let Some(water) = self.water {
            self.ripple(out, water, t);
            return;
        }
        let p = Place { w: w as f32, h: h as f32, s: h as f32 / DESIGN, hours: self.hours, ridges: vec![], culms: vec![], leaves: vec![] };
        let lit = |i: usize, k: f32, c: Rgb| {
            let b = self.base[i];
            self.tint.turn_px(px([(b >> 16 & 255) as f32 + c[0] * k, (b >> 8 & 255) as f32 + c[1] * k, (b & 255) as f32 + c[2] * k]))
        };
        let shore = ((SHORE * p.h).ceil() as usize).min(h);
        let left = w * 3 / 10;
        bands(&mut out[shore * w..], w, |first, band| {
            for (i, row) in band.chunks_mut(w).enumerate() {
                let y = shore + first + i;
                for (x, o) in row.iter_mut().enumerate().skip(left) {
                    let k = p.road(x as f32 + 0.5, y as f32 + 0.5, t);
                    if k > 0.0 {
                        *o = lit(y * w + x, k, self.hours.road);
                    }
                }
            }
        });
        // a star is a pixel of the design and a faint ring round it
        let r = (1.6 * p.s).max(0.7);
        for s in &self.stars {
            let twinkle = 1.0 + 0.5 * ((s.turn + s.pace * t).sin() - s.turn.sin());
            let n = r.ceil() as i32;
            for dy in -n..=n {
                for dx in -n..=n {
                    let (x, y) = (s.x + dx, s.y + dy);
                    if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
                        continue;
                    }
                    let k = (-((dx * dx + dy * dy) as f32) / (r * r * 0.45)).exp() * s.light * twinkle.max(0.0);
                    if k > 0.004 {
                        let i = y as usize * w + x as usize;
                        out[i] = lit(i, k, [204.0, 242.0, 255.0]);
                    }
                }
            }
        }
    }
}

/// What `make` draws, the last one kept and shared (the wallpaper and the settings' pictures ask again
/// and again).
pub(crate) fn kept(which: Wallpaper, w: usize, h: usize, tint: Tint, make: impl FnOnce() -> Vec<u32>) -> Arc<Vec<u32>> {
    type Kept = Option<((Wallpaper, usize, usize, Tint), std::sync::Weak<Vec<u32>>)>;
    static KEPT: Mutex<Kept> = Mutex::new(None);
    let key = (which, w, h, tint);
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(px) = k.as_ref().filter(|(was, _)| *was == key).and_then(|(_, px)| px.upgrade()) {
        return px;
    }
    let px = Arc::new(make());
    *k = Some((key, Arc::downgrade(&px)));
    px
}

/// The lake at `w` x `h` in `tint`, kept while it is used.
pub fn lake_in(w: usize, h: usize, tint: Tint) -> Arc<Vec<u32>> {
    kept(Wallpaper::Lake, w, h, tint, || Lake::new_tinted(w, h, tint).still())
}

/// [`lake_in`] in the person's look now.
pub fn lake(w: usize, h: usize) -> Arc<Vec<u32>> {
    lake_in(w, h, crate::personalize::tint())
}

/// `from` moved along by `whole` and `part` 256ths of a pixel, its ends held: two parts of a colour in one sum, and no end to look for but
/// at the ends.
fn sway_row(row: &mut [u32], from: &[u32], whole: i32, part: u32) {
    let mix = |a: u32, b: u32| {
        let two = |sh: u32| (((a >> sh) & 0x00FF_00FF) * (256 - part) + ((b >> sh) & 0x00FF_00FF) * part) >> 8 & 0x00FF_00FF;
        (two(0) | (two(8) & 0xFF) << 8) & 0x00FF_FFFF
    };
    let w = row.len().min(from.len());
    let g = |x: i64| from[x.clamp(0, w as i64 - 1) as usize];
    let whole = whole as i64;
    // both of a pixel's two within the row
    let first = (-whole).clamp(0, w as i64) as usize;
    let last = (w as i64 - 1 - whole).clamp(first as i64, w as i64) as usize;
    for x in (0..first).chain(last..w) {
        row[x] = mix(g(x as i64 + whole), g(x as i64 + whole + 1));
    }
    if first < last {
        let at = (first as i64 + whole) as usize;
        let n = last - first;
        for ((o, &a), &b) in row[first..last].iter_mut().zip(&from[at..at + n]).zip(&from[at + 1..at + 1 + n]) {
            *o = mix(a, b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_surface::look::{Look, PRESETS};

    fn light(p: u32) -> u32 {
        ((p >> 16 & 255) * 213 + (p >> 8 & 255) * 715 + (p & 255) * 72) / 1000
    }

    fn mean(px: &[u32]) -> u32 {
        px.iter().map(|p| light(*p)).sum::<u32>() / px.len() as u32
    }

    /// The published first words of the generator for its usual seed.
    /// A row of the water is what its pixels are one by one, moved as far as a row and further.
    #[test]
    fn a_row_sways_the_same() {
        let from: Vec<u32> = (0..37u32).map(|i| i.wrapping_mul(0x9E37_79B1) >> 8).collect();
        for whole in [-60, -37, -36, -3, -1, 0, 1, 5, 35, 36, 37, 90] {
            for part in [0, 1, 128, 255] {
                let mut row = vec![0; 37];
                sway_row(&mut row, &from, whole, part);
                for (x, &o) in row.iter().enumerate() {
                    let g = |x: i32| from[x.clamp(0, 36) as usize];
                    let (a, b) = (g(x as i32 + whole), g(x as i32 + whole + 1));
                    let m = |sh: u32| ((a >> sh & 255) * (256 - part) + (b >> sh & 255) * part) >> 8;
                    assert_eq!(o, m(16) << 16 | m(8) << 8 | m(0), "{whole} {part} {x}");
                }
            }
        }
    }

    /// A frame put over another of the same lake is the frame made anew.
    #[test]
    fn a_frame_goes_over_the_one_before() {
        let l = Lake::new(320, 180);
        let mut kept = Vec::new();
        for t in [1.0, 2.5, 7.0] {
            l.frame_into(t, &mut kept);
            assert!(kept == l.frame(t), "{t}");
        }
    }

    #[test]
    fn the_twister_is_the_published_one() {
        let mut t = Twister::new(5489);
        assert_eq!([t.word(), t.word(), t.word()], [3_499_211_612, 581_869_302, 3_890_346_734]);
    }

    #[test]
    fn any_size_is_drawn() {
        for (w, h) in [(0, 0), (0, 5), (5, 0), (1, 1), (2, 3), (40, 700), (700, 40), (320, 200)] {
            for l in [Lake::new_tinted(w, h, Tint::NONE), Lake::drawn(w, h, Tint::NONE)] {
            assert_eq!((l.size(), l.still().len(), l.frame(1.0e6).len()), ((w, h), w * h, w * h), "{w}x{h}");
            }
        }
    }

    /// The login page's frames change the water's light and the stars, nothing else.
    #[test]
    fn only_the_light_moves() {
        let (w, h) = (480, 300);
        let l = Lake::drawn(w, h, Tint::NONE);
        let (a, b) = (l.still(), l.frame(2.5));
        assert_eq!(a, l.frame(0.0));
        let moved: Vec<usize> = (0..w * h).filter(|&i| a[i] != b[i]).collect();
        assert!(moved.iter().filter(|&&i| i / w >= 192).count() > 500, "the moon's road");
        for i in moved {
            let (x, y) = (i % w, i / w);
            assert!(x > w * 22 / 100 && (y >= 192 || y <= h / 2 + 2), "{x},{y}");
        }
    }

    /// The picture made ahead is there, and only its water moves.
    #[test]
    fn only_the_water_moves() {
        for tint in [Tint::NONE, Look::of(PRESETS.iter().find(|p| p.light).unwrap()).palette(12, None).tint()] {
            let (w, h) = (640, 400);
            let l = Lake::new_tinted(w, h, tint);
            let water = l.water.expect("the picture reads") as usize;
            assert!((240..250).contains(&water), "{water}");
            let (a, b) = (l.still(), l.frame(2.5));
            assert_eq!(a[..water * w], b[..water * w]);
            assert!((water * w..w * h).filter(|&i| a[i] != b[i]).count() > w * h / 10);
        }
    }

    /// Every theme: the moon the brightest of the night, a light look a light picture, the hue the theme's.
    #[test]
    fn every_theme_has_its_lake() {
        let (w, h) = (240, 150);
        for p in PRESETS.iter() {
            let tint = Look::of(p).palette(if p.light { 12 } else { 0 }, None).tint();
            let px = Lake::new_tinted(w, h, tint).still();
            let moon = (h / 8 * w..h * 3 / 8 * w).map(|i| light(px[i])).max().unwrap();
            let all = mean(&px);
            if p.light {
                assert!(all > 150 && moon > 220, "{}: {all} {moon}", p.id);
            } else {
                assert!(all < 70 && moon > 170, "{}: {all} {moon}", p.id);
            }
        }
    }

    #[test]
    fn the_last_one_is_kept_while_used() {
        let a = lake_in(64, 40, Tint::NONE);
        assert!(Arc::ptr_eq(&a, &lake_in(64, 40, Tint::NONE)));
        assert_eq!(lake_in(40, 64, Tint::NONE).len(), 40 * 64);
    }
}
