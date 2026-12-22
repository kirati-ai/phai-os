//! Makes the wallpaper's pictures (assets/wallpaper/lake-night, lake-morning): a lake among mountains worked
//! out ray by ray, all from noise and light, no picture of anyone's. The mountains are a worn height field
//! (steep places take less detail), with shadows, snow, trees and haze; the moon's seas, craters and rays
//! stand where the near side has them; the water is small waves mirroring all of it.
//!
//! `cargo run --release -p phai-display --example lake_render -- 2560 1600 3 night.ppm` (some ten minutes),
//! `-- 2560 1600 2 morning.ppm day`; then to JPEG at quality 93.
use std::sync::atomic::{AtomicUsize, Ordering};
type V = [f32; 3];
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V, k: f32) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn had(a: V, b: V) -> V {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn nor(a: V) -> V {
    mul(a, 1.0 / dot(a, a).sqrt())
}
fn mix(a: V, b: V, t: f32) -> V {
    add(mul(a, 1.0 - t), mul(b, t))
}
fn ss(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn h2(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E3779B1) ^ (y as u32).wrapping_mul(0x85EBCA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A2D39);
    ((n ^ (n >> 15)) >> 8) as f32 / 16777216.0
}
// value noise and its slopes
fn nd(x: f32, y: f32) -> [f32; 3] {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (i, j) = (ix as i32, iy as i32);
    let u = fx * fx * fx * (fx * (fx * 6. - 15.) + 10.);
    let v = fy * fy * fy * (fy * (fy * 6. - 15.) + 10.);
    let du = 30. * fx * fx * (fx * (fx - 2.) + 1.);
    let dv = 30. * fy * fy * (fy * (fy - 2.) + 1.);
    let (a, b, c, d) = (h2(i, j), h2(i + 1, j), h2(i, j + 1), h2(i + 1, j + 1));
    let (k1, k2, k4) = (b - a, c - a, a - b - c + d);
    [
        a + k1 * u + k2 * v + k4 * u * v,
        du * (k1 + k4 * v),
        dv * (k2 + k4 * u),
    ]
}
fn fbm(mut x: f32, mut y: f32, o: usize) -> f32 {
    let (mut s, mut a) = (0., 0.5);
    for _ in 0..o {
        s += a * nd(x, y)[0];
        a *= 0.5;
        let t = 1.6 * x + 1.2 * y;
        y = -1.2 * x + 1.6 * y;
        x = t;
    }
    s
}
// eroded: steep places take less detail; x,z in km
fn ground(x: f32, z: f32, o: usize) -> f32 {
    let (mut px, mut pz) = (x * 0.42 + 11.3, z * 0.42 + 4.7);
    let (mut s, mut a, mut dx, mut dz) = (0f32, 1f32, 0f32, 0f32);
    for _ in 0..o {
        let n = nd(px, pz);
        dx += n[1];
        dz += n[2];
        s += a * n[0] / (1. + dx * dx + dz * dz);
        a *= 0.49;
        let t = 1.6 * px + 1.2 * pz;
        pz = -1.2 * px + 1.6 * pz;
        px = t;
    }
    // the lake's bowl: open in the middle, mountains round it
    let far = ss(4.2, 11.0, z + 0.55 * (x * 0.9).sin());
    let side = ss(1.4, 5.2, (x - 0.25).abs() - 0.10 * z);
    let lift = (far * 0.95 + side * 0.6 * ss(1.0, 4.0, z)).min(1.25);
    let peak = 1.35 * (-((x - 1.0) / 2.6).powi(2) - ((z - 13.5) / 4.2).powi(2)).exp();
    -0.18 + lift * (s * 1.25 - 0.10) + peak * (0.35 + 0.65 * s)
}
const EYE: V = [0.0, 0.055, 0.0];
static DAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn day() -> bool {
    DAY.load(Ordering::Relaxed)
}
fn moon() -> V {
    nor([0.335, 0.345, 1.0])
}
fn march(o: V, d: V, far: f32, oct: usize) -> f32 {
    let mut t = 0.3;
    let mut last = t;
    for _ in 0..420 {
        let p = add(o, mul(d, t));
        if p[1] > 3.2 && d[1] > 0. {
            return -1.;
        }
        let h = p[1] - ground(p[0], p[2], oct);
        if h < 0.0004 * t {
            let (mut a, mut b) = (last, t);
            for _ in 0..9 {
                let m = (a + b) / 2.;
                let q = add(o, mul(d, m));
                if q[1] < ground(q[0], q[2], oct) {
                    b = m
                } else {
                    a = m
                }
            }
            return b;
        }
        last = t;
        t += (h * 0.42).max(0.0012 * t);
        if t > far {
            return -1.;
        }
    }
    -1.
}
fn clouds(d: V) -> (f32, f32) {
    if d[1] < 0.01 {
        return (0., 0.);
    }
    let k = 1.0 / (d[1] + 0.09);
    let (x, z) = (d[0] * k * 1.1 + 3.0, d[2] * k * 0.75);
    let w = fbm(x * 0.7 + 5., z * 1.6, 4);
    let c = fbm(x * 0.9 + w * 1.5, z * 2.3 + w * 1.1, 8);
    let m = ss(0.50, 0.80, c);
    let e = fbm(x * 0.9 + w * 1.5 + 0.12, z * 2.3 + w * 1.1 + 0.12, 6);
    (m, ((c - e) * 5. + 0.5).clamp(0., 1.))
}
// the near side: its seas where they are (x to the east, y to the north, of the radius), craters, rays
fn face(x: f32, y: f32) -> f32 {
    const SEAS: [(f32, f32, f32, f32, f32); 20] = [
        (0.37, 0.31, 0.13, 0.12, 0.8),
        (0.63, 0.02, 0.14, 0.12, 0.8),
        (0.52, -0.08, 0.10, 0.14, 0.6),
        (-0.50, 0.12, 0.22, 0.20, 0.6),
        (-0.26, 0.53, 0.29, 0.25, 0.9),
        (0.28, 0.46, 0.185, 0.165, 1.0),
        (0.47, 0.15, 0.235, 0.18, 1.0),
        (0.82, 0.29, 0.075, 0.105, 1.0),
        (0.75, -0.10, 0.115, 0.18, 0.9),
        (0.55, -0.26, 0.10, 0.10, 0.85),
        (-0.72, 0.30, 0.20, 0.27, 0.85),
        (-0.66, 0.02, 0.25, 0.21, 0.8),
        (-0.58, -0.40, 0.115, 0.115, 0.95),
        (-0.27, -0.35, 0.19, 0.15, 0.75),
        (-0.36, -0.13, 0.17, 0.12, 0.75),
        (0.06, 0.23, 0.09, 0.07, 0.6),
        (-0.05, 0.81, 0.34, 0.05, 0.35),
        (0.30, 0.80, 0.14, 0.05, 0.3),
        (-0.02, 0.03, 0.12, 0.07, 0.45),
        (-0.46, 0.33, 0.16, 0.14, 0.55),
    ];
    let wx = x + (fbm(x * 3.1 + 4., y * 3.1 + 8., 7) - 0.48) * 0.42;
    let wy = y + (fbm(x * 3.1 + 31., y * 3.1 + 17., 7) - 0.48) * 0.42;
    let mut sea = 0f32;
    for (cx, cy, rx, ry, k) in SEAS {
        let q = (((wx - cx) / rx).powi(2) + ((wy - cy) / ry).powi(2)).sqrt();
        sea = 1. - (1. - sea) * (1. - k * ss(1.38, 0.50, q));
    }
    let land = 0.86 + 0.55 * (fbm(x * 7. + 2., y * 7. + 5., 7) - 0.49);
    let mut a = land * (1. - sea) + sea * (0.36 + 0.34 * (fbm(x * 6. + 9., y * 6. + 3., 5) - 0.49));
    // craters on the highlands, in cells of three sizes
    for (f, k) in [(11f32, 0.07f32), (21., 0.07), (38., 0.06)] {
        let (gx, gy) = (x * f, y * f);
        let (i, j) = (gx.floor() as i32, gy.floor() as i32);
        for di in -1..=1 {
            for dj in -1..=1 {
                let (ci, cj) = (i + di, j + dj);
                if h2(ci + 91, cj - 37) < 0.62 {
                    continue;
                }
                let (cx, cy) = (ci as f32 + h2(ci, cj), cj as f32 + h2(cj + 5, ci));
                let rr = 0.16 + 0.30 * h2(ci - 9, cj + 3);
                let q = ((gx - cx).powi(2) + (gy - cy).powi(2)).sqrt() / rr;
                let e = k * (1. - 0.75 * sea);
                a += e * ((-((q - 1.) * 5.).powi(2)).exp() * 0.8 - ss(0.95, 0.4, q) * 0.7);
            }
        }
    }
    for (cx, cy, r, k, n) in [
        (-0.14f32, -0.69f32, 0.030f32, 0.34f32, 13f32),
        (-0.33, 0.17, 0.026, 0.26, 11.),
        (-0.61, 0.14, 0.014, 0.22, 9.),
        (-0.68, 0.40, 0.014, 0.30, 7.),
        (0.60, 0.28, 0.012, 0.14, 7.),
        (0.86, -0.15, 0.012, 0.12, 7.),
    ] {
        let (dx, dy) = (x - cx, y - cy);
        let q = (dx * dx + dy * dy).sqrt();
        let an = dy.atan2(dx);
        let ray = ss(0.50, 0.78, nd(an * n * 0.5 + cx * 50., 3. + q * 1.5)[0])
            * (0.6 + 0.8 * fbm(x * 14., y * 14., 3));
        let reach = if r > 0.028 { 0.62 } else { 0.20 };
        a += k
            * (ray * (-q / reach * 1.7).exp() * 0.62 * ss(r * 0.7, r * 2., q)
                + (-(q / (r * 2.2)).powi(2)).exp() * 0.8);
        a -= 0.30 * k * (-((q - r * 1.0) / (r * 0.35)).powi(2)).exp();
    }
    a.clamp(0.18, 1.25)
}
fn sky(d: V, stars: bool) -> V {
    if day() {
        let m = moon();
        let up = d[1].max(0.);
        let ang = dot(d, m).clamp(-1., 1.).acos();
        let mut c = mix(
            [0.62, 0.72, 0.72],
            [0.13, 0.31, 0.44],
            1. - (-up * 2.6).exp(),
        );
        c = add(c, mul([1.0, 0.86, 0.62], 0.42 * (-ang * 4.).exp()));
        let (cv, cl) = clouds(d);
        c = mix(
            c,
            add([0.66, 0.70, 0.71], mul([0.34, 0.29, 0.20], cl)),
            cv * 0.8 * ss(0., 0.12, up),
        );
        return add(
            c,
            mul(
                [1.0, 0.95, 0.82],
                (if stars { 2.2 } else { 1.2 }) * ss(0.044, 0.036, ang),
            ),
        );
    }
    let m = moon();
    let up = d[1].max(0.);
    let mu = dot(d, m).clamp(-1., 1.);
    let mut c = mix(
        [0.022, 0.064, 0.080],
        [0.0022, 0.008, 0.019],
        1. - (-up * 4.2).exp(),
    );
    let ang = mu.acos();
    c = add(
        c,
        mul(
            [0.20, 0.34, 0.36],
            0.22 * (-ang * 8.5).exp() + 0.075 * (-ang * 2.4).exp(),
        ),
    );
    let (cv, cl) = clouds(d);
    if stars {
        let s = 900.;
        let (a, b) = ((d[0] / d[2] * s), (d[1] / d[2] * s));
        let (i, j) = (a.floor() as i32, b.floor() as i32);
        let r = h2(i, j);
        if r > 0.9982 {
            let l = h2(i + 7, j - 3).powi(5);
            let (fx, fy) = (a - a.floor() - 0.5, b - b.floor() - 0.5);
            c = add(
                c,
                mul(
                    mix([0.8, 0.9, 1.0], [1., 0.9, 0.75], h2(j, i)),
                    (0.12 + 2.2 * l)
                        * (-(fx * fx + fy * fy) * 9.).exp()
                        * (1. - cv)
                        * ss(0.02, 0.2, up),
                ),
            )
        }
    }
    let r = 0.043f32;
    if ang < r * 1.02 {
        let rt = nor([m[2], 0., -m[0]]);
        let upv = [
            m[1] * rt[2] - m[2] * rt[1],
            m[2] * rt[0] - m[0] * rt[2],
            m[0] * rt[1] - m[1] * rt[0],
        ];
        let (x, y) = (dot(d, rt) / r, dot(d, upv) / r);
        let q = (x * x + y * y).min(1.);
        let z = (1. - q).sqrt();
        let a = face(x, y) * (0.72 + 0.28 * z.sqrt());
        let mo = mul([1.0, 0.97, 0.88], 0.60 * a.powf(1.6));
        c = mix(c, mo, ss(r * 1.015, r * 0.985, ang) * (1. - cv * 0.30));
    }
    let near = (-ang * 4.0).exp();
    let lit = add(
        [0.016, 0.034, 0.043],
        mul([0.42, 0.52, 0.50], near * (0.35 + 0.9 * cl)),
    );
    mix(c, lit, cv * 0.72 * ss(0.0, 0.12, up))
}
fn shade(o: V, d: V, oct: usize) -> Option<(V, f32)> {
    let t = march(o, d, 34., oct.min(8));
    if t < 0. {
        return None;
    }
    let p = add(o, mul(d, t));
    if p[1] < 0. && o[1] >= 0. && d[1] < 0. {
        return None;
    }
    let e = 0.0009 * t + 0.0006;
    let g = |x: f32, z: f32| ground(x, z, oct);
    let h = g(p[0], p[2]);
    let n = nor([
        -(g(p[0] + e, p[2]) - h) / e,
        1.,
        -(g(p[0], p[2] + e) - h) / e,
    ]);
    let m = moon();
    let mut sh = 1f32;
    let mut s = 0.03;
    for _ in 0..70 {
        let q = add(p, mul(m, s));
        if q[1] > 2.6 {
            break;
        }
        let k = q[1] - ground(q[0], q[2], 6);
        sh = sh.min(14. * k / s);
        if sh < 0. {
            sh = 0.;
            break;
        }
        s += k.max(0.03)
    }
    let dif = dot(n, m).max(0.) * sh;
    let amb = 0.5 + 0.5 * n[1];
    let nz = fbm(p[0] * 9., p[2] * 9., 5);
    let rock = mul([0.17, 0.18, 0.18], 0.6 + 0.9 * nz);
    let wood = mul(
        [0.030, 0.055, 0.045],
        0.5 + 1.2 * fbm(p[0] * 60., p[2] * 60., 3),
    );
    let snow = ss(0.95, 1.45, p[1] + 0.35 * (nz - 0.5)) * ss(0.55, 0.78, n[1]);
    let tree = ss(0.42, 0.66, n[1]) * (1. - ss(0.55, 1.0, p[1] + 0.3 * (nz - 0.5)));
    let mut a = mix(rock, wood, tree);
    a = mix(a, [0.72, 0.76, 0.80], snow);
    let rim = (dot(d, m).max(0.)).powi(6) * (1. - n[1]).max(0.) * 0.05;
    if day() {
        let a = add(mul(a, 1.35), [0.02, 0.03, 0.02]);
        let mut c = had(
            a,
            add(
                mul([1.0, 0.90, 0.72], dif * 2.3),
                mul([0.62, 0.74, 0.80], amb * 0.95),
            ),
        );
        let mu = dot(d, m).max(0.);
        let hz = mix([0.50, 0.64, 0.66], [0.88, 0.80, 0.64], mu.powi(9) * 0.7);
        let f = 1. - (-(t * 0.040) * (1.0 + 1.6 * (-p[1].max(0.) * 2.6).exp())).exp();
        c = mix(c, hz, f);
        return Some((c, t));
    }
    let mut c = add(
        had(
            a,
            add(
                mul([0.92, 1.02, 1.0], dif * 1.55),
                mul([0.10, 0.20, 0.25], amb * 0.85),
            ),
        ),
        mul([0.5, 0.7, 0.7], rim * sh),
    );
    // haze: thin high up, thick low over the water, lit toward the moon
    let mu = dot(d, m).max(0.);
    let hz = mix([0.022, 0.062, 0.076], [0.16, 0.27, 0.28], mu.powi(9) * 0.55);
    let f = 1. - (-(t * 0.043) * (1.0 + 1.6 * (-p[1].max(0.) * 3.2).exp())).exp();
    c = mix(c, hz, f);
    Some((c, t))
}
fn scene(d: V, oct: usize) -> V {
    let tw = if d[1] < 0. { -EYE[1] / d[1] } else { f32::MAX };
    match shade(EYE, d, oct) {
        Some((c, t)) if t < tw => c,
        _ if tw > 60. => sky(d, true),
        _ => {
            let p = add(EYE, mul(d, tw));
            // small waves, finer near, smoothed by distance
            let x = p[0] * 1000.;
            let z = p[2] * 1000.;
            let calm = ss(0.40, 0.62, fbm(p[0] * 1.1 + 3., p[2] * 0.55, 4));
            let am = (0.0022 + 0.017 * calm * calm) / (1. + tw * 0.30);
            let mut nx = 0.;
            let mut nz = 0.;
            let mut f = 0.05;
            let mut a = 1.;
            for i in 0..6 {
                let q = nd(x * f * 0.55 + i as f32 * 17., z * f + i as f32 * 9.);
                nx += a * q[1] * 0.6;
                nz += a * q[2];
                f *= 1.9;
                a *= 0.72;
                if f * tw * 1000. * 0.0006 > 2. {
                    break;
                }
            }
            let n = nor([-nx * am, 1., -nz * am]);
            let k = 2. * dot(d, n);
            let mut r = add(d, mul(n, -k));
            r[1] = r[1].abs().max(0.004);
            r = nor(r);
            let fr = 0.02 + 0.98 * (1. - dot(mul(d, -1.), n).max(0.)).powi(5);
            let refl = match shade([p[0], 0.002, p[2]], r, 7) {
                Some((c, _)) => c,
                None => sky(r, false).map(|v| v.min(3.0)),
            };
            let m = moon();
            let hv = nor(add(m, mul(d, -1.)));
            let nh = dot(n, hv).max(0.);
            let gl = nh.powf(5200.) * 3.0 + nh.powf(900.) * 0.30 + nh.powf(160.) * 0.035;
            if day() {
                let mut c = add(mul(refl, 0.40 + 0.55 * fr), [0.03, 0.085, 0.09]);
                c = add(c, mul([1.0, 0.92, 0.75], gl * 0.35));
                let f = (1. - (-tw * 0.10).exp()) * 0.75;
                return mix(c, [0.56, 0.69, 0.70], f);
            }
            let mut c = add(
                mul(refl, fr.max(0.10) * 0.96),
                mul([0.003, 0.012, 0.015], 1.),
            );
            c = add(c, mul([0.86, 0.98, 0.94], gl * (0.25 + fr)));
            let mu = dot(d, m).max(0.);
            let hz = mix([0.022, 0.062, 0.076], [0.16, 0.27, 0.28], mu.powi(9) * 0.5);
            let f = (1. - (-tw * 0.075).exp()) * 0.75;
            mix(c, hz, f)
        }
    }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h, aa) = (
        a[1].parse::<usize>().unwrap(),
        a[2].parse::<usize>().unwrap(),
        a[3].parse::<usize>().unwrap(),
    );
    DAY.store(a.len() > 5, Ordering::Relaxed);
    let mut buf = vec![[0f32; 3]; w * h];
    let next = AtomicUsize::new(0);
    let ptr = buf.as_mut_ptr() as usize;
    std::thread::scope(|s| {
        for _ in 0..6 {
            let next = &next;
            s.spawn(move || loop {
                let y = next.fetch_add(1, Ordering::Relaxed);
                if y >= h {
                    break;
                }
                for x in 0..w {
                    let mut c = [0.; 3];
                    for i in 0..aa {
                        for j in 0..aa {
                            let (ox, oy) = (
                                (i as f32 + h2(x as i32 * 3 + i as i32, y as i32 * 5 + j as i32))
                                    / aa as f32,
                                (j as f32 + h2(y as i32 * 7 + j as i32, x as i32 * 11 + i as i32))
                                    / aa as f32,
                            );
                            let u = (x as f32 + ox - w as f32 / 2.) / h as f32;
                            let v = (h as f32 * 0.60 - (y as f32 + oy)) / h as f32;
                            let d = nor([u * 0.98, v * 0.98, 1.0]);
                            let k = scene(d, 11);
                            c = add(c, k.map(|v| v.min(4.)));
                        }
                    }
                    unsafe { *(ptr as *mut V).add(y * w + x) = mul(c, 1. / (aa * aa) as f32) }
                }
            });
        }
    });
    // bloom round the bright, then a film curve
    let bw = w / 4;
    let bh = h / 4;
    let mut b = vec![[0f32; 3]; bw * bh];
    for y in 0..bh {
        for x in 0..bw {
            let mut c = [0.; 3];
            for i in 0..4 {
                for j in 0..4 {
                    let p = buf[(y * 4 + j) * w + x * 4 + i];
                    let l = (p[0] + p[1] + p[2]) / 3.;
                    c = add(
                        c,
                        mul(
                            p,
                            ((l - if day() { 1.1 } else { 0.45 }) * 2.).clamp(0., 1.) / 16.,
                        ),
                    )
                }
            }
            b[y * bw + x] = c
        }
    }
    for r in [bh / 90 + 1, bh / 45 + 1, bh / 45 + 1] {
        for pass in 0..2 {
            let src = b.clone();
            for y in 0..bh {
                for x in 0..bw {
                    let mut c = [0.; 3];
                    for k in 0..=2 * r {
                        let o = k as i32 - r as i32;
                        let (xx, yy) = if pass == 0 {
                            ((x as i32 + o).clamp(0, bw as i32 - 1), y as i32)
                        } else {
                            (x as i32, (y as i32 + o).clamp(0, bh as i32 - 1))
                        };
                        c = add(c, src[yy as usize * bw + xx as usize])
                    }
                    b[y * bw + x] = mul(c, 1. / (2 * r + 1) as f32)
                }
            }
        }
    }
    let mut out = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let mut c = add(
                buf[y * w + x],
                mul(b[(y / 4).min(bh - 1) * bw + (x / 4).min(bw - 1)], 0.35),
            );
            let (u, v) = (x as f32 / w as f32 - 0.5, y as f32 / h as f32 - 0.5);
            c = mul(
                c,
                (1. - if day() { 0.15 } else { 0.55 } * (u * u + v * v))
                    * if day() { 1.02 } else { 1.55 },
            );
            let g = (h2(x as i32, y as i32 + 9999) - 0.5) * 0.008;
            for k in 0..3 {
                let v = c[k];
                let t = (v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14);
                out.push(((t.clamp(0., 1.).powf(1. / 2.2) + g).clamp(0., 1.) * 255.) as u8)
            }
        }
    }
    use std::io::Write;
    let mut f = std::fs::File::create(&a[4]).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    f.write_all(&out).unwrap();
}
