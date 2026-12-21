//! High dynamic range made 8-bit sRGB, for every reader whose pictures may be brighter than white
//! (JPEG XR's scRGB, AVIF's PQ and HLG): the light past white rolled into it ([`ToneMap`]), the
//! light then encoded by sRGB's curve ([`SrgbCurve`]), and the two transfer functions of ITU-R
//! BT.2100 (PQ and HLG) turned into light relative to SDR's white ([`pq`], [`hlg`]).

/// Tone mapping of light past white: below the knee (0.75, sRGB 225) nothing changes; from it
/// to the picture's brightest (the 99.9th percentile of each pixel's largest channel, so a few
/// hot pixels do not dim the rest) an extended Reinhard shoulder, of slope 1 at the knee, rolls
/// it into white. On the largest channel, R, G and B scaled alike: the hue is kept.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ToneMap {
    /// the brightest, over the knee and past white: (peak - knee) / (1 - knee)
    pub(crate) w: f32,
}

pub(crate) const KNEE: f32 = 0.75;

impl ToneMap {
    /// None when the picture is no brighter than white, to within coding's overshoot (it is
    /// shown as it is).
    pub(crate) fn of(light: &[Vec<f32>]) -> Option<ToneMap> {
        let n = light[0].len();
        ToneMap::of_peaks((0..n).map(|i| light[0][i].max(light[1][i]).max(light[2][i])))
    }

    /// [`ToneMap::of`] from each pixel's largest channel, one after another (a reader that makes
    /// its light as it goes, as AVIF's, keeps no planes of it).
    pub(crate) fn of_peaks(peaks: impl Iterator<Item = f32>) -> Option<ToneMap> {
        // a histogram of log2 of each pixel's largest channel past white, 1/32 of a stop a bin
        // up to 2^20; past it (and infinity) in the last; NaN counted nowhere
        const BINS: usize = 20 * 32 + 1;
        let mut hist = vec![0usize; BINS];
        let mut n = 0usize;
        for m in peaks {
            n += 1;
            if m > 1.0 {
                hist[((m.log2() * 32.0) as usize).min(BINS - 1)] += 1;
            }
        }
        // the smallest edge with at most a thousandth of the pixels past it
        let most = n / 1000;
        let (mut past, mut bin) = (0usize, BINS);
        while bin > 0 && past + hist[bin - 1] <= most {
            past += hist[bin - 1];
            bin -= 1;
        }
        // up to 3/32 of a stop past white (6.7 %) is lossy coding's overshoot, not light: as it is
        if bin <= 3 {
            return None;
        }
        let peak = f32::powf(2.0, bin as f32 / 32.0);
        Some(ToneMap { w: (peak - KNEE) / (1.0 - KNEE) })
    }

    /// The map for a known `peak` (the content's brightest, white 1): none when it is within
    /// 3/32 of a stop of white, as [`ToneMap::of_peaks`].
    pub(crate) fn of_peak(peak: f32) -> Option<ToneMap> {
        if peak.is_nan() || peak <= f32::powf(2.0, 3.0 / 32.0) {
            return None;
        }
        Some(ToneMap { w: (peak - KNEE) / (1.0 - KNEE) })
    }

    pub(crate) fn apply(self, c: &mut [f32; 3]) {
        let m = c[0].max(c[1]).max(c[2]);
        if m.is_nan() || m <= KNEE {
            return;
        }
        let to = KNEE + (1.0 - KNEE) * self.shoulder((m - KNEE) / (1.0 - KNEE));
        let k = if m.is_finite() { to / m } else { 0.0 };
        for v in c.iter_mut() {
            *v = if m.is_finite() { *v * k } else if v.is_infinite() && *v > 0.0 { 1.0 } else { 0.0 };
        }
    }

    /// y over the knee in its units to 0..1: y (1 + y / w^2) / (1 + y), 1 at w and past it.
    fn shoulder(self, y: f32) -> f32 {
        if y >= self.w {
            return 1.0;
        }
        (y * (1.0 + y / (self.w * self.w)) / (1.0 + y)).min(1.0)
    }
}

/// Linear light (0 to 1, past it clipped) to 8-bit sRGB (IEC 61966-2-1), rounded to the
/// nearest: by the 255 linear values where each step begins, so no power per sample.
pub(crate) struct SrgbCurve([f32; 255]);

impl SrgbCurve {
    pub(crate) fn new() -> SrgbCurve {
        let mut t = [0f32; 255];
        for (k, t) in t.iter_mut().enumerate() {
            let v = (k as f64 + 0.5) / 255.0;
            *t = (if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }) as f32;
        }
        SrgbCurve(t)
    }

    /// NaN and below 0 as 0.
    pub(crate) fn encode(&self, v: f32) -> u8 {
        self.0.partition_point(|&t| t <= v) as u8
    }
}


/// Light of BT.2100's PQ (SMPTE ST 2084): `e` (0 to 1) as light relative to SDR's white, which
/// ITU-R BT.2408 puts at 203 cd/m2 (so 1.0 is that white and 10000 cd/m2 is 49.3).
pub(crate) fn pq_light(e: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 4096.0 * 128.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 4096.0 * 32.0;
    const C3: f32 = 2392.0 / 4096.0 * 32.0;
    let p = e.clamp(0.0, 1.0).powf(1.0 / M2);
    let y = ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1);
    y * (10000.0 / 203.0)
}

/// HLG's (ARIB STD-B67, BT.2100) inverse OETF: `e` (0 to 1) as scene light (0 to 1).
pub(crate) fn hlg_scene(e: f32) -> f32 {
    const A: f32 = 0.178_832_77;
    const B: f32 = 1.0 - 4.0 * A;
    const C: f32 = 0.559_910_7; // 0.5 - a ln(4a)
    let e = e.clamp(0.0, 1.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - C) / A).exp() + B) / 12.0
    }
}

/// HLG's three channels of scene light (from [`hlg_scene`]) as display light relative to SDR's
/// white: BT.2100's OOTF for a display of 1000 cd/m2 (gamma 1.2), its luminance by `luma`'s
/// weights (R, G, B), then 203 cd/m2 taken as 1.0 (BT.2408).
pub(crate) fn hlg_display(c: [f32; 3], luma: [f32; 3]) -> [f32; 3] {
    let ys = (luma[0] * c[0] + luma[1] * c[1] + luma[2] * c[2]).max(0.0);
    let k = if ys > 0.0 { 1000.0 / 203.0 * ys.powf(0.2) } else { 0.0 };
    c.map(|v| v * k)
}

/// H.273's colour primaries (x, y of white, red, green, blue).
pub(crate) fn primaries(code: u8) -> Option<[[f32; 2]; 4]> {
    const D65: [f32; 2] = [0.3127, 0.3290];
    Some(match code {
        1 => [D65, [0.64, 0.33], [0.30, 0.60], [0.15, 0.06]],
        4 => [[0.310, 0.316], [0.67, 0.33], [0.21, 0.71], [0.14, 0.08]],
        5 => [D65, [0.64, 0.33], [0.29, 0.60], [0.15, 0.06]],
        6 | 7 => [D65, [0.630, 0.340], [0.310, 0.595], [0.155, 0.070]],
        8 => [[0.310, 0.316], [0.681, 0.319], [0.243, 0.692], [0.145, 0.049]],
        9 => [D65, [0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
        10 => [[1.0 / 3.0, 1.0 / 3.0], [1.0, 0.0], [0.0, 1.0], [0.0, 0.0]],
        11 => [[0.314, 0.351], [0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
        12 => [D65, [0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
        22 => [D65, [0.630, 0.340], [0.295, 0.605], [0.155, 0.077]],
        _ => return None,
    })
}

/// RGB to XYZ of primaries (Y of white 1): the columns are R, G and B.
pub(crate) fn rgb_to_xyz(p: [[f32; 2]; 4]) -> Option<[[f32; 3]; 3]> {
    let xyz = |c: [f32; 2]| [c[0] / c[1], 1.0, (1.0 - c[0] - c[1]) / c[1]];
    if p.iter().any(|c| c[1] <= 0.0) {
        return None;
    }
    let (w, r, g, b) = (xyz(p[0]), xyz(p[1]), xyz(p[2]), xyz(p[3]));
    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let s = mul_v(invert(m)?, w);
    Some([0, 1, 2].map(|i| [m[i][0] * s[0], m[i][1] * s[1], m[i][2] * s[2]]))
}

pub(crate) fn invert(m: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let c = |a: usize, b: usize, c: usize, d: usize| m[a][b] * m[c][d] - m[a][d] * m[c][b];
    Some([
        [c(1, 1, 2, 2) / det, -c(0, 1, 2, 2) / det, c(0, 1, 1, 2) / det],
        [-c(1, 0, 2, 2) / det, c(0, 0, 2, 2) / det, -c(0, 0, 1, 2) / det],
        [c(1, 0, 2, 1) / det, -c(0, 0, 2, 1) / det, c(0, 0, 1, 1) / det],
    ])
}

pub(crate) fn mul_v(m: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

pub(crate) fn mul(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    [0, 1, 2].map(|i| [0, 1, 2].map(|j| a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j]))
}

/// A transfer function's light by a table of 4097 points (straight between them): one look up
/// per sample instead of powers.
pub(crate) struct Curve(Vec<f32>);

impl Curve {
    pub(crate) fn new(f: impl Fn(f32) -> f32) -> Curve {
        Curve((0..=4096).map(|k| f(k as f32 / 4096.0)).collect())
    }

    pub(crate) fn at(&self, e: f32) -> f32 {
        let x = e.clamp(0.0, 1.0) * 4096.0;
        let i = (x as usize).min(4095);
        let t = x - i as f32;
        self.0[i] + (self.0[i + 1] - self.0[i]) * t
    }
}

/// High dynamic range made 8-bit sRGB in `rgba` (`w` pixels a row): `e(i)` gives pixel `i`'s R', G', B'
/// (0 to 1) by PQ (`pq`) or HLG in H.273's `primaries`, `a(i)` its alpha. Each is made light
/// relative to SDR's white (BT.2408's 203 cd/m2), taken to BT.709's primaries, rolled into white
/// by the picture's own brightest ([`ToneMap`]) and encoded by sRGB's curve; two passes over the
/// pixels, no plane of light kept.
pub(crate) fn to_srgb(rgba: &mut [u8], w: usize, primaries_code: u8, pq: bool, max_cll: Option<f32>, e: impl Fn(usize) -> [f32; 3] + Sync, a: impl Fn(usize) -> u8 + Sync) -> Result<(), crate::Error> {
    use crate::Error;
    let prim = primaries(primaries_code).or(primaries(9)).ok_or(Error::Short)?;
    let to_xyz = rgb_to_xyz(prim).ok_or(Error::Bad("primaries that make no colours"))?;
    let from_xyz = invert(rgb_to_xyz(primaries(1).ok_or(Error::Short)?).ok_or(Error::Short)?).ok_or(Error::Short)?;
    let to709 = mul(from_xyz, to_xyz);
    let luma = to_xyz[1];
    let curve = if pq { Curve::new(pq_light) } else { Curve::new(hlg_scene) };
    let light = |i: usize| -> [f32; 3] {
        let l = e(i).map(|v| curve.at(v));
        let l = if pq { l } else { hlg_display(l, luma) };
        mul_v(to709, l)
    };
    let n = rgba.len() / 4;
    // PQ's light is absolute (cd/m2 / 203): a MaxCLL the file gives is its peak, else its pixels'
    let map = match max_cll.filter(|c| pq && c.is_finite()) {
        Some(c) => ToneMap::of_peak(c / 203.0),
        None => ToneMap::of_peaks((0..n).map(|i| {
            let l = light(i);
            l[0].max(l[1]).max(l[2])
        })),
    };
    let srgb = SrgbCurve::new();
    crate::par::rows(rgba, w * 4, |first, band| {
        for (k, px) in band.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = first * w + k;
            let mut l = light(i);
            if let Some(m) = map {
                m.apply(&mut l);
            }
            *px = [srgb.encode(l[0]), srgb.encode(l[1]), srgb.encode(l[2]), a(i)];
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pq_and_hlg_at_their_known_points() {
        // PQ: 0 is black, 1 is 10000 cd/m2, 0.58069 is about 203 cd/m2 (BT.2408's white)
        assert_eq!(pq_light(0.0), 0.0);
        assert!((pq_light(1.0) - 10000.0 / 203.0).abs() < 0.01, "{}", pq_light(1.0));
        assert!((pq_light(0.580_69) - 1.0).abs() < 0.01, "{}", pq_light(0.580_69));
        // 100 cd/m2 is PQ 0.5081
        assert!((pq_light(0.5081) * 203.0 - 100.0).abs() < 0.5);
        // HLG: 0.5 is a twelfth of scene light, 1.0 all of it
        assert!((hlg_scene(0.5) - 1.0 / 12.0).abs() < 1e-6);
        assert!((hlg_scene(1.0) - 1.0).abs() < 1e-4, "{}", hlg_scene(1.0));
        // HLG's peak white on a 1000 cd/m2 display: 1000 / 203 of SDR's white; 75 % HLG (BT.2408's
        // white for HLG) near 203 cd/m2
        let w = hlg_display([1.0; 3], [0.2627, 0.678, 0.0593]);
        assert!((w[0] - 1000.0 / 203.0).abs() < 0.01);
        let s = hlg_scene(0.75);
        let r = hlg_display([s; 3], [0.2627, 0.678, 0.0593]);
        assert!((r[0] - 1.0).abs() < 0.03, "{r:?}");
    }
}
