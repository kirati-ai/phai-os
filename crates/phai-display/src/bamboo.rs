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

struct Buf {
    w: usize,
    h: usize,
    c: Vec<Rgb>,
}

impl Buf {
    fn put(&mut self, x: i32, y: i32, col: Rgb, a: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h || a <= 0.0 {
            return;
        }
        let p = &mut self.c[y as usize * self.w + x as usize];
        let a = a.min(1.0);
        for k in 0..3 {
            p[k] = p[k] * (1.0 - a) + col[k] * a;
        }
    }

    fn add(&mut self, x: i32, y: i32, col: Rgb, a: f32) {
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

/// The grove at `w` x `h`, 0x00RRGGBB.
pub fn grove(w: usize, h: usize, seed: u32) -> Vec<u32> {
    let mut rng = Rng(seed.max(1));
    let mut b = Buf { w, h, c: vec![[0.0; 3]; w * h] };
    let (wf, hf) = (w as f32, h as f32);
    let s = hf / 800.0;
    // the sky: green-black, lit from the upper left
    let (top, bottom, glow) = (rgb(13, 44, 29), rgb(2, 8, 5), rgb(46, 130, 80));
    let (gx, gy) = (wf * 0.22, -hf * 0.15);
    for y in 0..h {
        let t = (y as f32 / hf).powf(0.8);
        let base = lerp(top, bottom, t);
        for x in 0..w {
            let d = ((x as f32 - gx).powi(2) + (y as f32 - gy).powi(2)).sqrt() / (hf * 1.1);
            let k = (1.0 - d).max(0.0).powi(2) * 0.55;
            b.c[y * w + x] = [base[0] + glow[0] * k, base[1] + glow[1] * k, base[2] + glow[2] * k];
        }
    }
    // far lights through the leaves
    for _ in 0..46 {
        let (x, y, r) = (rng.range(0.0, wf), rng.range(0.0, hf * 0.7), rng.range(4.0, 26.0) * s);
        let a = rng.range(0.04, 0.13);
        b.disc(x, y, r, rgb(120, 235, 165), a, r * 0.6, true);
    }
    let fog = rgb(14, 48, 33);
    let layers: [(usize, f32, f32, f32); 5] = [(17, 6.0, 10.0, 0.74), (12, 10.0, 17.0, 0.55), (8, 17.0, 27.0, 0.34), (5, 28.0, 44.0, 0.14), (3, 52.0, 80.0, 0.0)];
    for (li, &(n, wmin, wmax, fogk)) in layers.iter().enumerate() {
        for _ in 0..n {
            let width = rng.range(wmin, wmax) * s;
            let x0 = rng.range(-0.04, 1.04) * wf;
            let lean = rng.range(-0.07, 0.07) * hf;
            let bend = rng.range(-0.03, 0.03) * hf;
            let hue = rng.next();
            let base = if hue < 0.2 { rgb(104, 140, 64) } else if hue < 0.75 { rgb(60, 124, 66) } else { rgb(38, 92, 52) };
            let shade = 0.55 + 0.45 * (li as f32 / 4.0);
            let seg = rng.range(0.15, 0.26) * hf * (0.6 + 0.4 * li as f32 / 4.0).max(0.6);
            let first = rng.range(0.0, seg);
            let grain = rng.range(0.0, 6.28);
            let cx = |y: f32| x0 + lean * (y / hf) + bend * (std::f32::consts::PI * y / hf).sin();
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
            }
            // leaves from the upper nodes
            if li >= 1 {
                let mut yn = first;
                while yn < hf * 0.8 {
                    if rng.next() < 0.45 {
                        let count = 2 + (rng.next() * 4.0) as usize;
                        for _ in 0..count {
                            let side = if rng.next() < 0.5 { -1.0 } else { 1.0 };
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
                    yn += seg;
                }
            }
        }
        // light falls between the far culms, before the near ones stand in front of it
        if li == 2 {
            let beams = [(0.18, 26.0), (0.33, 14.0), (0.47, 34.0), (0.62, 12.0), (0.78, 22.0)];
            let (ca, sa) = (0.42f32.cos(), 0.42f32.sin());
            for y in 0..h {
                let fall = (1.0 - y as f32 / hf).max(0.0).powf(1.4);
                for x in 0..w {
                    let v = x as f32 * ca - y as f32 * sa;
                    let mut k = 0.0;
                    for &(c, bw) in &beams {
                        let d = (v - c * wf * ca) / (bw * s * 2.2);
                        k += (-d * d).exp();
                    }
                    let a = k * fall * 0.10;
                    if a > 0.002 {
                        b.add(x as i32, y as i32, rgb(150, 255, 190), a);
                    }
                }
            }
        }
    }
    // mist at the foot, the edges darkened
    let mist = rgb(8, 28, 18);
    for y in 0..h {
        for x in 0..w {
            let p = &mut b.c[y * w + x];
            let t = ((y as f32 / hf) - 0.82).max(0.0) / 0.18;
            *p = lerp(*p, mist, t * 0.45);
            let (dx, dy) = (x as f32 / wf - 0.5, y as f32 / hf - 0.45);
            let v = 1.0 - 0.75 * (dx * dx * 1.3 + dy * dy * 1.6).powf(1.1);
            for c in p.iter_mut() {
                *c *= v.max(0.25);
            }
        }
    }
    b.c.iter().map(|p| (p[0].clamp(0.0, 255.0) as u32) << 16 | (p[1].clamp(0.0, 255.0) as u32) << 8 | p[2].clamp(0.0, 255.0) as u32).collect()
}
