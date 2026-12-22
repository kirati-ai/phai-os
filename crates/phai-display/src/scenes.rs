//! The other wallpapers Phai OS comes with beside the lake and the grove (the owner, 2026-12-22, of the
//! drafts: "เอารูปไว้ใน wallpaper เลย นอกจากภาพ standard สวยดี"): mountains in the morning's mist, and ribbons
//! of light. Drawn by the CPU at the screen's own size, as the lake is, in the theme's colour, a light
//! one in a light look. They stay still, on the login page too.

use crate::lake::{bands, grain, kept, mix, plus, px, ridges, Hours, Place, Rgb};
use phai_surface::look::{Tint, Wallpaper};
use std::sync::Arc;

/// The sun's middle, of the width and the height, and its radius of the height.
const SUN: (f32, f32) = (0.66, 0.43);
const SUN_R: f32 = 0.038;

const DUSKY: Hours = Hours {
    sky: [[16.0, 44.0, 52.0], [38.0, 92.0, 92.0], [150.0, 176.0, 140.0], [244.0, 206.0, 140.0]],
    halo: [255.0, 190.0, 95.0],
    halo_light: 0.75,
    orb: [255.0, 248.0, 222.0],
    far: [120.0, 158.0, 140.0],
    near: [7.0, 30.0, 26.0],
    mist: [236.0, 214.0, 168.0],
    culm: ([6.0, 30.0, 22.0], [96.0, 150.0, 84.0]),
    leaf: [8.0, 38.0, 27.0],
    edges: 0.35,
    hue: 150.0,
    water: (0.0, [0.0; 3]),
    shore: [0.0; 3],
    road: [0.0; 3],
};

const PALE: Hours = Hours {
    sky: [[186.0, 218.0, 214.0], [212.0, 232.0, 220.0], [242.0, 240.0, 216.0], [252.0, 238.0, 206.0]],
    halo: [255.0, 236.0, 190.0],
    halo_light: 0.12,
    orb: [255.0, 253.0, 240.0],
    far: [188.0, 214.0, 204.0],
    near: [104.0, 150.0, 138.0],
    mist: [246.0, 242.0, 226.0],
    culm: ([70.0, 112.0, 78.0], [164.0, 200.0, 132.0]),
    leaf: [82.0, 128.0, 92.0],
    edges: 0.06,
    hue: 150.0,
    water: (0.0, [0.0; 3]),
    shore: [0.0; 3],
    road: [0.0; 3],
};

fn turned(c: Rgb, tint: &Tint) -> Rgb {
    let p = tint.turn_px(px(c));
    [(p >> 16 & 255) as f32, (p >> 8 & 255) as f32, (p & 255) as f32]
}

/// Mountains in the morning's mist. The theme colours the high sky, the mountains and the bamboo; the
/// sun and what it lights keep their warmth (a sun turned with them would come out green in a blue one).
pub fn dawn(w: usize, h: usize, tint: Tint) -> Vec<u32> {
    let mut hours = if tint.is_light() { PALE } else { DUSKY };
    let tint = tint.from_hue(hours.hue);
    if !tint.is_none() {
        let [high, middle, ..] = &mut hours.sky;
        for c in [high, middle, &mut hours.far, &mut hours.near, &mut hours.culm.0, &mut hours.culm.1, &mut hours.leaf] {
            *c = turned(*c, &tint);
        }
    }
    let hours = hours;
    let p = Place::with(w, h, &hours, ridges(11, 7, 0.42, 0.53, 0.8, &hours), 5, &[(0.035, 58.0, 0.03), (0.105, 34.0, -0.02), (0.955, 48.0, -0.035)]);
    let mut out = vec![0u32; w * h];
    let k = &hours.sky;
    bands(&mut out, w, |first, band| {
        let mut leaves = vec![0.0f32; w];
        for (i, row) in band.chunks_mut(w).enumerate() {
            let y = (first + i) as f32 + 0.5;
            let v = y / p.h;
            let t = |a: f32, b: f32| ((v - a) / (b - a)).clamp(0.0, 1.0);
            let sky = if v < 0.25 { mix(k[0], k[1], t(0.0, 0.25)) } else if v < 0.45 { mix(k[1], k[2], t(0.25, 0.45)) } else { mix(k[2], k[3], t(0.45, 0.55)) };
            leaves.fill(0.0);
            p.leaves(y, &mut leaves);
            for (x, o) in row.iter_mut().enumerate() {
                let xf = x as f32 + 0.5;
                let far = ((xf - SUN.0 * p.w).powi(2) + (y - SUN.1 * p.h).powi(2)).sqrt() / p.h;
                let mut c = sky;
                plus(&mut c, hours.halo, (-(far / 0.48).powi(2) * 2.5).exp() * hours.halo_light);
                plus(&mut c, hours.orb, (-(far / 0.112).powi(2) * 2.5).exp() * hours.halo_light);
                c = c.map(|v| v.min(255.0));
                c = mix(c, hours.orb, ((SUN_R - far) * p.h + 0.5).clamp(0.0, 1.0));
                c = p.mountains(c, xf, y, 1.5);
                c = p.bamboo(xf, y, c);
                c = mix(c, hours.leaf, leaves[x]);
                let (e, g) = (p.edges(xf, y), grain(x, first + i) * 3.0);
                *o = px([c[0] * e + g, c[1] * e + g, c[2] * e + g]);
            }
        }
    });
    out
}

const RIBBONS: usize = 15;

/// Ribbons of light, one over the other, all in the theme's hue.
pub fn ribbon(w: usize, h: usize, tint: Tint) -> Vec<u32> {
    let light = tint.is_light();
    let tint = tint.from_hue(150.0);
    let (wf, hf) = (w as f32, h as f32);
    let s = hf / 1200.0;
    // each ribbon's upper edge, width, colour and the light on its edge: they change along the width only
    let mut lines = vec![[0.0f32; 6]; w * RIBBONS];
    for (x, col) in lines.chunks_mut(RIBBONS).enumerate() {
        let u = (x as f32 + 0.5) / wf;
        for (i, l) in col.iter_mut().enumerate() {
            let t = i as f32 / (RIBBONS - 1) as f32;
            let top = (0.98 - 0.72 * t + (u * 3.4 + t * 1.9 + 0.5).sin() * (0.20 + 0.06 * t) - u * 0.30 + (u * 7.0 + t * 4.0).sin() * 0.018) * hf;
            let wide = hf * (0.10 + 0.05 * (u * 2.6 + t * 3.0).sin());
            let k = 0.85 + 0.30 * (u * 3.0 + t * 5.0).sin();
            let c = if light { mix([150.0, 206.0, 180.0], [206.0, 238.0, 222.0], t) } else { mix([18.0, 120.0, 84.0], [96.0, 222.0, 150.0], t).map(|v| v * k) };
            *l = [top, wide, c[0], c[1], c[2], 0.4 + 0.6 * (u * 3.1 + t * 2.0).sin().powi(2)];
        }
    }
    let mut out = vec![0u32; w * h];
    bands(&mut out, w, |first, band| {
        for (i, row) in band.chunks_mut(w).enumerate() {
            let y = (first + i) as f32 + 0.5;
            let v = y / hf;
            let ground = if light { mix([236.0, 246.0, 241.0], [214.0, 234.0, 224.0], v) } else { mix([3.0, 20.0, 18.0], [2.0, 10.0, 12.0], v) };
            for (x, o) in row.iter_mut().enumerate() {
                let xf = x as f32 + 0.5;
                let mut c = ground;
                if !light {
                    let glow = |cx: f32, cy: f32| (-(((xf - cx * wf).powi(2) + (y - cy * hf).powi(2)) / (0.8 * hf).powi(2)) * 2.5).exp();
                    plus(&mut c, [10.0, 90.0, 66.0], glow(0.75, 0.2) * 0.8);
                    plus(&mut c, [6.0, 60.0, 70.0], glow(0.2, 0.95) * 0.7);
                }
                for l in &lines[x * RIBBONS..(x + 1) * RIBBONS] {
                    let far = y - l[0];
                    let near = far / s.max(0.3);
                    if far > 0.0 && far < l[1] {
                        let f = (1.0 - far / l[1]).powf(1.7) * (far / 1.6).min(1.0) * ((l[1] - far) / 1.6).min(1.0);
                        if light {
                            c = mix(c, [l[2], l[3], l[4]], f * 0.7);
                        } else {
                            c = c.map(|v| v * (1.0 - f * 0.55));
                            plus(&mut c, [l[2], l[3], l[4]], f * 0.62);
                        }
                    }
                    if near.abs() < 8.0 {
                        let e = (-(near / 2.2).powi(2)).exp() * l[5];
                        if light {
                            c = mix(c, [255.0; 3], e * 0.7);
                        } else {
                            plus(&mut c, [190.0, 255.0, 215.0], e * 0.32);
                        }
                    }
                }
                let e = 1.0 - if light { 0.06 } else { 0.35 } * (((xf / wf - 0.5).powi(2) + (v - 0.5).powi(2)) * 1.7).min(1.0);
                let g = grain(x, first + i) * 3.0;
                *o = tint.turn_px(px([c[0] * e + g, c[1] * e + g, c[2] * e + g]));
            }
        }
    });
    out
}

/// Phai's own wallpapers, in the order the settings show them, with their Thai and English names.
pub const OURS: [(Wallpaper, &str, &str); 4] =
    [(Wallpaper::Lake, "ทะเลสาบ", "Lake"), (Wallpaper::Grove, "ป่าไผ่", "Grove"), (Wallpaper::Dawn, "หมอกเช้า", "Dawn"), (Wallpaper::Ribbon, "ริ้วแสง", "Ribbons")];

/// One of [`OURS`] at `w` x `h` in `tint`; a picture of the person's or a plain colour gives the lake.
pub fn still(which: Wallpaper, w: usize, h: usize, tint: Tint) -> Vec<u32> {
    match which {
        Wallpaper::Dawn => dawn(w, h, tint),
        Wallpaper::Ribbon => ribbon(w, h, tint),
        Wallpaper::Grove => crate::bamboo::Grove::new_tinted(w, h, 0x5EED_0B5, tint).still(),
        _ => crate::lake::Lake::new_tinted(w, h, tint).still(),
    }
}

/// [`still`], the last one kept while it is used.
pub fn shared(which: Wallpaper, w: usize, h: usize, tint: Tint) -> Arc<Vec<u32>> {
    kept(which, w, h, tint, || still(which, w, h, tint))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_surface::look::{Look, PRESETS};

    #[test]
    fn any_size_is_drawn() {
        for (w, h) in [(0, 0), (0, 5), (5, 0), (1, 1), (2, 3), (40, 700), (700, 40), (320, 200)] {
            for f in [dawn, ribbon] {
                assert_eq!(f(w, h, Tint::NONE).len(), w * h, "{w}x{h}");
            }
        }
    }

    /// Each is a dark picture in a dark theme and a light one in a light, and differs from theme to theme.
    #[test]
    fn every_theme_has_its_own() {
        let mean = |px: &[u32]| px.iter().map(|p| ((p >> 16 & 255) * 213 + (p >> 8 & 255) * 715 + (p & 255) * 72) / 1000).sum::<u32>() / px.len() as u32;
        for which in [Wallpaper::Dawn, Wallpaper::Ribbon] {
            let mut seen = std::collections::HashSet::new();
            for p in PRESETS.iter() {
                let tint = Look::of(p).palette(if p.light { 12 } else { 0 }, None).tint();
                let px = still(which, 160, 100, tint);
                let m = mean(&px);
                assert!(if p.light { m > 150 } else { m < 125 }, "{which:?} {}: {m}", p.id);
                assert!(seen.insert(px), "{which:?} {}", p.id);
            }
        }
    }

    #[test]
    fn one_kept_is_not_given_for_another() {
        let a = shared(Wallpaper::Dawn, 64, 40, Tint::NONE);
        assert!(Arc::ptr_eq(&a, &shared(Wallpaper::Dawn, 64, 40, Tint::NONE)));
        assert_ne!(*a, *shared(Wallpaper::Ribbon, 64, 40, Tint::NONE));
    }
}
