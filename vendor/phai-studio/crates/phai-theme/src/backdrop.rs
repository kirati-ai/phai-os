//! A window's backdrop drawn by code (docs/theme-plan.md 4; phai-os's request 2): the bamboo grove
//! of Phai's look - depths of culms with nodes and leaves in the light of one colour, fog between
//! them, swaying - lifted from phai-os's `phai-admin/src/grove.rs` (its still SVG) and `glass.js`
//! (its sway), with what a theme may change: the colour, how many depths, how fast it sways.
//!
//! A theme says it as a background picture: `window { background-image: grove(#1f8a4c, 4, 1); }`
//! (colour, depths 1 to 8, speed - 0 still). The same scene, made once from a fixed seed so every
//! machine shows the same grove, is drawn by the CPU into pixels ([`Grove::paint`]: Windows, Phai
//! OS, the designer - no graphics card needed) and written as SVG ([`Grove::svg`]: the web).

use crate::Color;

/// `grove(colour, depths, speed)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grove {
    /// The light the grove stands in: its culms, leaves and sky are shades of it.
    pub color: Color,
    /// Depths of culms, far to near (1 to 8; Phai's own: 4).
    pub layers: u8,
    /// How fast it sways: 0 still, 1 as Phai OS's (a slow breath), 2 twice that.
    pub speed: f32,
}

impl Default for Grove {
    fn default() -> Self {
        Grove { color: Color::rgb(0x1f, 0x8a, 0x4c), layers: 4, speed: 1.0 }
    }
}

/// A small fixed pseudo-random sequence (grove.rs's linear congruential generator).
struct Seq(u64);

impl Seq {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The scene's width and height (it covers the window as CSS's `cover` does).
const W: f64 = 1600.0;
const H: f64 = 1000.0;

struct Leaf {
    x: f64,
    y: f64,
    /// Degrees, signed by its side.
    angle: f64,
    len: f64,
    side: f64,
}

struct Culm {
    depth: usize,
    x: f64,
    w: f64,
    nodes: Vec<f64>,
    leaves: Vec<Leaf>,
    /// Where in its sway it starts.
    phase: f64,
}

/// A shade of the grove's colour: `k` times it, each channel, kept in 0..255 (Phai's own emerald
/// gives grove.rs's colours: `k` 1 is its nearest light, 0.13 a node's dark).
fn shade(c: Color, k: f64) -> (f64, f64, f64) {
    let m = |v: u8| (v as f64 * k).clamp(0.0, 255.0);
    (m(c.r), m(c.g), m(c.b))
}

fn hex((r, g, b): (f64, f64, f64)) -> String {
    format!("#{:02x}{:02x}{:02x}", r.round() as u8, g.round() as u8, b.round() as u8)
}

impl Grove {
    /// `grove(...)`'s inside: a colour, then whole numbers or not - the depths, then the speed; each
    /// may be left out (`grove()` is Phai's own grove).
    pub fn parse(t: &str) -> Option<Grove> {
        let inner = t.trim().strip_prefix("grove(")?.strip_suffix(')')?;
        let mut g = Grove::default();
        let mut numbers = Vec::new();
        for part in split_top(inner) {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if let Some(c) = crate::parse_color(p) {
                g.color = c;
            } else if let Ok(n) = p.parse::<f32>() {
                numbers.push(n);
            } else {
                return None;
            }
        }
        match numbers.as_slice() {
            [] => {}
            [l] => g.layers = layers(*l)?,
            [l, s] => {
                g.layers = layers(*l)?;
                g.speed = speed(*s)?;
            }
            _ => return None,
        }
        Some(g)
    }

    /// As a theme writes it.
    pub fn css(&self) -> String {
        format!("grove({}, {}, {})", self.color.hex(), self.layers, trim(self.speed))
    }

    /// The colour a window shows where its backdrop is not drawn (what Windows paints itself, a
    /// moment before): the sky's middle.
    pub fn base(&self) -> Color {
        let (r, g, b) = shade(self.color, 0.22);
        Color::rgb(r as u8, g as u8, b as u8)
    }

    /// Whether it moves (a window then draws it again, a few times a second).
    pub fn sways(&self) -> bool {
        self.speed > 0.0
    }

    /// The scene: every culm of every depth, its nodes and leaves, from the fixed seed.
    fn scene(&self) -> Vec<Culm> {
        let mut r = Seq(0x5048_4149);
        let n = self.layers.clamp(1, 8) as usize;
        let mut out = Vec::new();
        for depth in 0..n {
            // Phai OS's four depths spread over however many: the far one thin and many, the near
            // one wide and few
            let d = if n == 1 { 2.0 } else { depth as f64 * 3.0 / (n - 1) as f64 };
            let (spacing, width) = (150.0 + d * 90.0, 18.0 + d * 16.0);
            let mut x = -r.next() * spacing;
            while x < W + 50.0 {
                let w = width * (0.7 + 0.6 * r.next());
                if r.next() > 0.2 {
                    let node = 150.0 + d * 40.0 + r.next() * 80.0;
                    let mut y = r.next() * node;
                    let mut c = Culm { depth, x, w, nodes: vec![], leaves: vec![], phase: r.next() * std::f64::consts::TAU };
                    while y < H {
                        c.nodes.push(y);
                        if d > 0.5 && r.next() > 0.55 {
                            let len = 70.0 + d * 35.0;
                            let side = if r.next() > 0.5 { 1.0 } else { -1.0 };
                            for k in 0..3 {
                                let angle = (25.0 + 22.0 * k as f64 + r.next() * 10.0) * side;
                                c.leaves.push(Leaf { x: if side > 0.0 { w } else { 0.0 }, y, angle, len, side });
                            }
                        }
                        y += node;
                    }
                    out.push(c);
                }
                x += spacing * (0.6 + 0.8 * r.next());
            }
        }
        out
    }

    /// The depth's place from far (0) to near (3), as Phai OS's four.
    fn depth_of(&self, depth: usize) -> f64 {
        let n = self.layers.clamp(1, 8) as usize;
        if n == 1 { 2.0 } else { depth as f64 * 3.0 / (n - 1) as f64 }
    }

    /// The culm's shades at depth `d` (0 far .. 3 near): its dark edges and its lit side.
    fn culm_shades(&self, d: f64) -> ((f64, f64, f64), (f64, f64, f64)) {
        (shade(self.color, 0.35 + 0.117 * d), shade(self.color, 0.54 + 0.23 * d))
    }

    /// How far culm `c` leans at height `y` at time `t` seconds (scene units): its top the most.
    fn lean(&self, c: &Culm, y: f64, t: f64) -> f64 {
        if !self.sways() {
            return 0.0;
        }
        let d = self.depth_of(c.depth);
        (t * 0.35 * self.speed as f64 + c.phase).sin() * 10.0 * (1.0 - y / H) * (d * 0.5 + 0.5)
    }

    /// The still picture as SVG (`width` x `height` of the scene, drawn to cover its box): for a
    /// web page, the same grove the pixels show.
    pub fn svg(&self) -> String {
        self.svg_with(false)
    }

    /// As [`Grove::svg`], swaying as [`Grove::paint`] sways it when its speed is not 0: each depth
    /// leans from its foot and back (SVG's own animation, which a browser runs in a background
    /// picture too, with no script).
    pub fn svg_moving(&self) -> String {
        self.svg_with(self.sways())
    }

    fn svg_with(&self, moving: bool) -> String {
        let sky = (shade(self.color, 0.62), shade(self.color, 0.22));
        let mut s = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1600 1000\" preserveAspectRatio=\"xMidYMid slice\"><defs><radialGradient id=\"sky\" cx=\"50%\" cy=\"0%\" r=\"90%\"><stop offset=\"0\" stop-color=\"{}\"/><stop offset=\".55\" stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"#000\"/></radialGradient>",
            hex(sky.0),
            hex(sky.1)
        );
        let n = self.layers.clamp(1, 8) as usize;
        for depth in 0..n {
            let (dark, light) = self.culm_shades(self.depth_of(depth));
            s += &format!("<linearGradient id=\"c{depth}\" x1=\"0\" x2=\"1\"><stop offset=\"0\" stop-color=\"{}\"/><stop offset=\".3\" stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient>", hex(dark), hex(light), hex(dark));
        }
        s += "</defs><rect width=\"1600\" height=\"1000\" fill=\"url(#sky)\"/>";
        let culms = self.scene();
        let (node_dark, node_light, leaf, fog) = (hex(shade(self.color, 0.13)), hex(shade(self.color, 1.54)), hex(shade(self.color, 0.88)), hex(shade(self.color, 0.08)));
        for depth in 0..n {
            let opacity = 0.45 + self.depth_of(depth) * 0.18;
            if moving {
                // leaning from the foot: the top moves the most, as the pixels' sway
                let lean = (10.0 * (self.depth_of(depth) * 0.5 + 0.5) / H).atan().to_degrees();
                let dur = std::f64::consts::TAU / (0.35 * self.speed as f64);
                s += &format!("<g transform=\"translate(0 1000)\"><g><animateTransform attributeName=\"transform\" type=\"skewX\" values=\"0;{lean:.2};0;-{lean:.2};0\" dur=\"{dur:.1}s\" begin=\"-{:.1}s\" repeatCount=\"indefinite\"/><g transform=\"translate(0 -1000)\">", dur * depth as f64 / n as f64);
            }
            for c in culms.iter().filter(|c| c.depth == depth) {
                s += &format!("<g opacity=\"{opacity:.2}\"><rect x=\"{:.0}\" y=\"-10\" width=\"{:.0}\" height=\"1020\" fill=\"url(#c{depth})\"/>", c.x, c.w);
                for y in &c.nodes {
                    s += &format!("<rect x=\"{:.0}\" y=\"{y:.0}\" width=\"{:.0}\" height=\"3\" fill=\"{node_dark}\"/><rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"1.5\" fill=\"{node_light}\" opacity=\".35\"/>", c.x - 1.0, c.w + 2.0, c.x, y - 2.0, c.w);
                }
                for l in &c.leaves {
                    s += &format!(
                        "<path d=\"M0 0Q{:.0} {:.0} {:.0} 0Q{:.0} {:.0} 0 0z\" fill=\"{leaf}\" transform=\"translate({:.0} {:.0}) rotate({:.0})\"/>",
                        l.len * 0.45 * l.side,
                        -l.len * 0.12,
                        l.len * l.side,
                        l.len * 0.45 * l.side,
                        l.len * 0.12,
                        c.x + l.x,
                        l.y,
                        l.angle
                    );
                }
                s += "</g>";
            }
            if moving {
                s += "</g></g></g>";
            }
            if depth + 1 < n {
                s += &format!("<rect width=\"1600\" height=\"1000\" fill=\"{fog}\" opacity=\".35\"/>");
            }
        }
        s += "<rect width=\"1600\" height=\"1000\" fill=\"#000\" opacity=\".38\"/></svg>";
        s
    }

    /// The grove in `w` x `h` pixels at time `t` seconds, covering them as the SVG covers its box:
    /// RGBA, row by row, every pixel opaque. Drawn by the CPU alone.
    pub fn paint(&self, w: usize, h: usize, t: f64) -> Vec<u8> {
        let mut px = vec![(0.0f64, 0.0f64, 0.0f64); w * h];
        if w == 0 || h == 0 {
            return vec![];
        }
        // scene units per pixel, and where the scene's corner is
        let s = (w as f64 / W).max(h as f64 / H);
        let (ox, oy) = ((w as f64 - W * s) / 2.0, (h as f64 - H * s) / 2.0);
        let to_px = |x: f64, y: f64| (x * s + ox, y * s + oy);
        // the sky: a glow at the top middle, into black
        let (sky0, sky1) = (shade(self.color, 0.62), shade(self.color, 0.22));
        for py in 0..h {
            let sy = (py as f64 + 0.5 - oy) / s;
            for pxx in 0..w {
                let sx = (pxx as f64 + 0.5 - ox) / s;
                // SVG's radial gradient over the box: an ellipse, radius 90% of each side
                let d = (((sx / W - 0.5) / 0.9).powi(2) + ((sy / H) / 0.9).powi(2)).sqrt().min(1.0);
                px[py * w + pxx] = if d < 0.55 { lerp3(sky0, sky1, d / 0.55) } else { lerp3(sky1, (0.0, 0.0, 0.0), (d - 0.55) / 0.45) };
            }
        }
        let culms = self.scene();
        let n = self.layers.clamp(1, 8) as usize;
        let (node_dark, node_light, leaf, fog) = (shade(self.color, 0.13), shade(self.color, 1.54), shade(self.color, 0.88), shade(self.color, 0.08));
        for depth in 0..n {
            let dd = self.depth_of(depth);
            let opacity = 0.45 + dd * 0.18;
            let (dark, light) = self.culm_shades(dd);
            for c in culms.iter().filter(|c| c.depth == depth) {
                // the culm, row by row (it leans as it sways), shaded round: a lit left side
                for py in 0..h {
                    let sy = (py as f64 + 0.5 - oy) / s;
                    let lean = self.lean(c, sy, t);
                    let (x0, _) = to_px(c.x + lean, sy);
                    let (x1, _) = to_px(c.x + lean + c.w, sy);
                    let (a, b) = (x0.floor().max(0.0) as usize, (x1.ceil().max(0.0) as usize).min(w));
                    for pxx in a..b {
                        let cover = coverage(pxx as f64, x0, x1);
                        let u = ((pxx as f64 + 0.5 - x0) / (x1 - x0)).clamp(0.0, 1.0);
                        let col = if u < 0.3 { lerp3(dark, light, u / 0.3) } else { lerp3(light, dark, (u - 0.3) / 0.7) };
                        blend(&mut px[py * w + pxx], col, opacity * cover);
                    }
                }
                // its nodes: a dark ring, a light line over it
                for y in &c.nodes {
                    let lean = self.lean(c, *y, t);
                    fill_rect(&mut px, w, h, to_px(c.x + lean - 1.0, *y), to_px(c.x + lean + c.w + 1.0, y + 3.0), node_dark, opacity);
                    fill_rect(&mut px, w, h, to_px(c.x + lean, y - 2.0), to_px(c.x + lean + c.w, y - 0.5), node_light, opacity * 0.35);
                }
                // its leaves: each two curves, turned from where it grows
                for l in &c.leaves {
                    let lean = self.lean(c, l.y, t);
                    let (bx, by) = (c.x + lean + l.x, l.y);
                    let (sa, ca) = l.angle.to_radians().sin_cos();
                    let mut pts = Vec::with_capacity(26);
                    for (cx, cy) in [(l.len * 0.45 * l.side, -l.len * 0.12), (l.len * 0.45 * l.side, l.len * 0.12)] {
                        let (from, to) = if cy < 0.0 { ((0.0, 0.0), (l.len * l.side, 0.0)) } else { ((l.len * l.side, 0.0), (0.0, 0.0)) };
                        for i in 0..=12 {
                            let q = i as f64 / 12.0;
                            let x = (1.0 - q) * (1.0 - q) * from.0 + 2.0 * (1.0 - q) * q * cx + q * q * to.0;
                            let y = (1.0 - q) * (1.0 - q) * from.1 + 2.0 * (1.0 - q) * q * cy + q * q * to.1;
                            pts.push(to_px(bx + x * ca - y * sa, by + x * sa + y * ca));
                        }
                    }
                    fill_polygon(&mut px, w, h, &pts, leaf, opacity);
                }
            }
            // fog between the depths
            if depth + 1 < n {
                for p in px.iter_mut() {
                    blend(p, fog, 0.35);
                }
            }
        }
        let mut out = Vec::with_capacity(w * h * 4);
        for (r, g, b) in px {
            // the last veil of dark
            out.extend_from_slice(&[(r * 0.62).round() as u8, (g * 0.62).round() as u8, (b * 0.62).round() as u8, 255]);
        }
        out
    }
}

/// Signed distance to a rounded box `w` x `h` with corners `k` (negative inside), glass.js's `sdr`.
fn rounded(x: f32, y: f32, w: f32, h: f32, k: f32) -> f32 {
    let (dx, dy) = ((x - w / 2.0).abs() - w / 2.0 + k, (y - h / 2.0).abs() - h / 2.0 + k);
    let out = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    out + dx.max(dy).min(0.0) - k
}

/// The rim of light on a glass box, as glass.js draws it - over the frost, so the blur never
/// softens it: the pixels within 3.5 of its rounded edge lit where the edge faces the light (from
/// above and a little left, moved by `tilt`, -1..1 each way: the pointer, a phone's tilt).
/// `px` is the box's own picture, `w` x `h`, four bytes a pixel (`bgra`: Windows' order), its
/// corners `radius`; `tint` the grove's colour turns the light a little.
pub fn rim(px: &mut [u8], w: usize, h: usize, radius: f32, tilt: [f32; 2], tint: Color, bgra: bool) {
    if w < 8 || h < 8 || px.len() < w * h * 4 {
        return;
    }
    let (fw, fh) = (w as f32, h as f32);
    let k = radius.clamp(0.0, fw.min(fh) / 2.0);
    let (lx, ly) = (-0.35 + tilt[0], -1.0 + tilt[1]);
    let ll = (lx * lx + ly * ly).sqrt().max(1e-5);
    let (lx, ly) = (lx / ll, ly / ll);
    // glass.js's light (0.75, 1, 0.85), a third of the way to the grove's colour
    let mix = |c: u8, l: f32| (l * (1.0 - 0.35) + l * 0.35 * (c as f32 / 255.0) * 1.6).min(1.0);
    let light = [mix(tint.r, 0.75), mix(tint.g, 1.0), mix(tint.b, 0.85)];
    let d = |x: f32, y: f32| rounded(x, y, fw, fh, k);
    // only the band along the edge: rows and columns near it, not the whole box
    for y in 0..h {
        let near_row = y < 5 || y + 5 > h;
        for x in 0..w {
            if !near_row && x >= 5 && x + 5 <= w && (k < 5.0 || (x as f32 > k + 4.0 && (x as f32) < fw - k - 4.0) || (y as f32 > k + 4.0 && (y as f32) < fh - k - 4.0)) {
                continue;
            }
            let (qx, qy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dd = d(qx, qy);
            if dd >= 0.0 || dd < -3.5 {
                continue;
            }
            let e = 0.6;
            let (gx, gy) = (d(qx + e, qy) - d(qx - e, qy), d(qx, qy + e) - d(qx, qy - e));
            let gl = (gx * gx + gy * gy).sqrt().max(1e-5);
            let sp = ((gx / gl) * lx + (gy / gl) * ly).max(0.0).powi(3);
            let t = (-dd / 3.5).clamp(0.0, 1.0);
            let a = sp * (1.0 - t * t * (3.0 - 2.0 * t)) * 0.9;
            if a <= 0.0 {
                continue;
            }
            let i = (y * w + x) * 4;
            let order = if bgra { [2, 1, 0] } else { [0, 1, 2] };
            for (c, l) in order.iter().zip(light) {
                px[i + c] = (px[i + c] as f32 + l * a * 255.0).min(255.0) as u8;
            }
        }
    }
}

/// Three box blurs of `k` pixels each way over 4-byte pixels (RGBA or BGRA alike), in place - as
/// near a Gaussian as the eye tells, `k` about a third of the radius asked for; the edges held at
/// their own colour. Frosted glass (`backdrop-filter: blur()`) on Windows and Phai OS.
pub fn blur(px: &mut [u8], w: usize, h: usize, k: usize) {
    if w == 0 || h == 0 || k == 0 || px.len() < w * h * 4 {
        return;
    }
    let mut line = vec![0u32; w.max(h) * 4];
    for _ in 0..3 {
        // across each row, then down each column: a running sum over 2k+1, the ends repeated
        for pass in 0..2 {
            let (n, lines) = if pass == 0 { (w, h) } else { (h, w) };
            let at = |i: usize, j: usize| if pass == 0 { (j * w + i) * 4 } else { (i * w + j) * 4 };
            for j in 0..lines {
                for i in 0..n {
                    for c in 0..4 {
                        line[i * 4 + c] = px[at(i, j) + c] as u32;
                    }
                }
                let span = (2 * k + 1) as u32;
                for c in 0..4 {
                    let get = |i: isize| line[(i.clamp(0, n as isize - 1) as usize) * 4 + c];
                    let mut sum: u32 = (-(k as isize)..=k as isize).map(get).sum();
                    for i in 0..n {
                        px[at(i, j) + c] = (sum / span) as u8;
                        sum = sum + get(i as isize + k as isize + 1) - get(i as isize - k as isize);
                    }
                }
            }
        }
    }
}

/// How much of pixel column `x` lies between `x0` and `x1` (soft edges).
fn coverage(x: f64, x0: f64, x1: f64) -> f64 {
    ((x + 1.0).min(x1) - x.max(x0)).clamp(0.0, 1.0)
}

fn lerp3(a: (f64, f64, f64), b: (f64, f64, f64), t: f64) -> (f64, f64, f64) {
    let t = t.clamp(0.0, 1.0);
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

fn blend(p: &mut (f64, f64, f64), c: (f64, f64, f64), a: f64) {
    *p = lerp3(*p, c, a);
}

/// A box from `a` to `b` (pixels), its edges soft.
fn fill_rect(px: &mut [(f64, f64, f64)], w: usize, h: usize, a: (f64, f64), b: (f64, f64), c: (f64, f64, f64), alpha: f64) {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    for py in (y0.floor().max(0.0) as usize)..(y1.ceil().max(0.0) as usize).min(h) {
        let cy = coverage(py as f64, y0, y1);
        for pxx in (x0.floor().max(0.0) as usize)..(x1.ceil().max(0.0) as usize).min(w) {
            blend(&mut px[py * w + pxx], c, alpha * cy * coverage(pxx as f64, x0, x1));
        }
    }
}

/// A closed shape filled, row by row, where a line from the left crosses it an odd number of times.
fn fill_polygon(px: &mut [(f64, f64, f64)], w: usize, h: usize, pts: &[(f64, f64)], c: (f64, f64, f64), alpha: f64) {
    let (ymin, ymax) = pts.iter().fold((f64::MAX, f64::MIN), |m, p| (m.0.min(p.1), m.1.max(p.1)));
    let mut xs = Vec::new();
    for py in (ymin.floor().max(0.0) as usize)..(ymax.ceil().max(0.0) as usize).min(h) {
        let y = py as f64 + 0.5;
        xs.clear();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if (a.1 <= y) != (b.1 <= y) {
                xs.push(a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks(2) {
            if let [x0, x1] = pair {
                for pxx in (x0.floor().max(0.0) as usize)..(x1.ceil().max(0.0) as usize).min(w) {
                    blend(&mut px[py * w + pxx], c, alpha * coverage(pxx as f64, *x0, *x1));
                }
            }
        }
    }
}

/// The parts of a function's inside, split at its commas outside brackets (`rgb(1, 2, 3), 4`).
fn split_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut from) = (0, 0);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

fn layers(n: f32) -> Option<u8> {
    (n.fract() == 0.0 && (1.0..=8.0).contains(&n)).then_some(n as u8)
}

fn speed(n: f32) -> Option<f32> {
    (0.0..=10.0).contains(&n).then_some(n)
}

fn trim(n: f32) -> String {
    let s = format!("{n:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grove_is_read_as_a_theme_says_it() {
        assert_eq!(Grove::parse("grove()"), Some(Grove::default()));
        let g = Grove::parse("grove(#2563eb, 6, 0.5)").unwrap();
        assert_eq!((g.color, g.layers, g.speed), (Color::rgb(0x25, 0x63, 0xeb), 6, 0.5));
        assert_eq!(Grove::parse("grove(rgb(16, 185, 129))").unwrap().color, Color::rgb(16, 185, 129));
        assert_eq!(Grove::parse("grove(3)").unwrap().layers, 3);
        assert!(Grove::parse("grove(#fff, 0)").is_none(), "no depth");
        assert!(Grove::parse("grove(#fff, 9)").is_none(), "eight at most");
        assert!(Grove::parse("grove(#fff, 2.5)").is_none(), "depths are whole");
        assert!(Grove::parse("grove(#fff, 4, -1)").is_none());
        assert!(Grove::parse("grove(bogus)").is_none());
        assert!(Grove::parse("linear-gradient(red, blue)").is_none());
        assert_eq!(Grove::parse(&g.css()), Some(g), "written as read");
        assert!(!Grove::parse("grove(#fff, 4, 0)").unwrap().sways());
    }

    /// The same grove every time and everywhere: its SVG as grove.rs made it (Phai's own colour
    /// gives grove.rs's own shades), small enough for a page; its pixels opaque, lit at the top
    /// middle, dark at the bottom, culms standing in it.
    #[test]
    fn the_same_grove_in_pixels_and_in_svg() {
        let g = Grove::default();
        let a = g.svg();
        assert_eq!(a, g.svg());
        assert!(a.starts_with("<svg") && a.ends_with("</svg>") && a.contains("rotate(") && a.contains("stop-color=\"#1f8a4c\""), "{}", &a[..400]);
        assert!(a.len() < 120_000, "{} bytes", a.len());
        let (w, h) = (320, 200);
        let px = g.paint(w, h, 0.0);
        assert_eq!(px.len(), w * h * 4);
        assert!(px.chunks(4).all(|p| p[3] == 255));
        let at = |x: usize, y: usize| {
            let i = (y * w + x) * 4;
            (px[i] as i32, px[i + 1] as i32, px[i + 2] as i32)
        };
        let lum = |c: (i32, i32, i32)| c.0 + c.1 + c.2;
        // green, as its colour is; never brighter than the light it stands in
        let mid = at(w / 2, 4);
        assert!(mid.1 > mid.0 && mid.1 > mid.2, "{mid:?}");
        assert!(px.chunks(4).all(|p| p[1] as i32 <= 0x8a * 2), "within its light");
        // the culms: across one row, the light rises and falls as it passes them
        let row: Vec<i32> = (0..w).map(|x| lum(at(x, h / 2))).collect();
        let changes = row.windows(2).filter(|p| (p[0] - p[1]).abs() > 6).count();
        assert!(changes > 8, "culms stand in it: {changes}");
        // another colour, another light: blue
        let blue = Grove { color: Color::rgb(0x25, 0x63, 0xeb), ..g }.paint(w, h, 0.0);
        assert!(blue[(4 * w + w / 2) * 4 + 2] > blue[(4 * w + w / 2) * 4 + 1]);
        // more depths, more culms; still: the same at any time; swaying: not
        assert!(Grove { layers: 6, ..g }.svg().matches("<g ").count() > a.matches("<g ").count());
        let still = Grove { speed: 0.0, ..g };
        assert_eq!(still.paint(w, h, 0.0), still.paint(w, h, 3.0));
        assert_ne!(g.paint(w, h, 0.0), g.paint(w, h, 3.0));
        // on a page: swaying by SVG's own animation, a still one as it was
        let moving = g.svg_moving();
        assert_eq!(moving.matches("<animateTransform").count(), 4);
        assert!(moving.len() < 125_000);
        assert_eq!(still.svg_moving(), still.svg());
        // the rim: lit at the top edge (the light from above), dark at the bottom, nothing inside;
        // tilted to the right, the right edge lights
        let mut glass = vec![20u8; 60 * 40 * 4];
        rim(&mut glass, 60, 40, 8.0, [0.0, 0.0], Color::rgb(0x10, 0xb9, 0x81), false);
        let lum = |px: &[u8], x: usize, y: usize| px[(y * 60 + x) * 4..(y * 60 + x) * 4 + 3].iter().map(|v| *v as i32).sum::<i32>();
        assert!(lum(&glass, 30, 0) > 3 * 20 + 150, "{}", lum(&glass, 30, 0));
        assert_eq!(lum(&glass, 30, 39), 60);
        assert_eq!(lum(&glass, 30, 20), 60);
        let mut right = vec![20u8; 60 * 40 * 4];
        rim(&mut right, 60, 40, 8.0, [1.6, 1.0], Color::rgb(0x10, 0xb9, 0x81), false);
        assert!(lum(&right, 59, 20) > lum(&glass, 59, 20) + 50, "{} {}", lum(&right, 59, 20), lum(&glass, 59, 20));
        // frosted: a sharp edge spread, a flat colour kept
        let mut edge: Vec<u8> = (0..40).flat_map(|x| if x < 20 { [0, 0, 0, 255] } else { [200, 200, 200, 255] }).collect();
        blur(&mut edge, 40, 1, 3);
        assert!(edge[19 * 4] > 40 && edge[19 * 4] < 160 && edge[0] == 0 && edge[39 * 4] == 200, "{:?}", &edge[..]);
        // any size, the scene covering it; none at all
        assert_eq!(g.paint(7, 900, 1.0).len(), 7 * 900 * 4);
        assert!(g.paint(0, 10, 0.0).is_empty());
    }
}
