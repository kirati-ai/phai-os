//! Colour management: a picture's ICC profile (ICC.1:2022, profile versions 2 and 4) read from
//! the spec and its colours turned to sRGB (IEC 61966-2-1), the colours every screen Phai draws on
//! is taken to show. From the device's colours to the profile connection space (PCS, XYZ or
//! CIELAB under D50) by the profile's AToB0 tag (lut8, lut16 or lutAToB: curves, a CLUT, a matrix)
//! or, without one, its matrix and tone curves (RGB) or grey tone curve; then from the PCS to sRGB
//! by sRGB's own colorants (adapted to D50, as sRGB's profile gives them). Nothing of a profile is
//! trusted: every count, offset and size is checked against the bytes, and a profile that is not
//! whole or asks for more than it holds is not used (the picture keeps its colours).

/// The device colours a profile is for (7.2.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    Gray,
    Rgb,
    Cmyk,
}

impl Space {
    pub fn channels(self) -> usize {
        match self {
            Space::Gray => 1,
            Space::Rgb => 3,
            Space::Cmyk => 4,
        }
    }
}

/// A one-dimensional curve of 0..1 to 0..1 (curveType, parametricCurveType).
#[derive(Debug, Clone)]
enum Curve {
    Identity,
    Gamma(f32),
    Table(Vec<u16>),
    /// a parametric function (Table 68) and its g, a, b, c, d, e, f
    Param(u16, [f32; 7]),
}

impl Curve {
    fn eval(&self, x: f32) -> f32 {
        let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
        let y = match self {
            Curve::Identity => x,
            Curve::Gamma(g) => x.powf(*g),
            Curve::Table(t) => {
                let at = x * (t.len() - 1) as f32;
                let i = (at as usize).min(t.len() - 2);
                let f = at - i as f32;
                (t[i] as f32 * (1.0 - f) + t[i + 1] as f32 * f) / 65535.0
            }
            Curve::Param(kind, p) => {
                let [g, a, b, c, d, e, f] = *p;
                let pow = |v: f32| if v > 0.0 { v.powf(g) } else { 0.0 };
                match kind {
                    0 => pow(x),
                    1 => {
                        if x >= -b / a {
                            pow(a * x + b)
                        } else {
                            0.0
                        }
                    }
                    2 => {
                        if x >= -b / a {
                            pow(a * x + b) + c
                        } else {
                            c
                        }
                    }
                    3 => {
                        if x >= d {
                            pow(a * x + b)
                        } else {
                            c * x
                        }
                    }
                    _ => {
                        if x >= d {
                            pow(a * x + b) + e
                        } else {
                            c * x + f
                        }
                    }
                }
            }
        };
        if y.is_nan() { 0.0 } else { y.clamp(0.0, 1.0) }
    }
}

/// A multi-dimensional table: `grid[k]` points along input k (the first varying least
/// rapidly), `outputs` values of 0..65535 at each.
#[derive(Debug, Clone)]
struct Clut {
    grid: Vec<usize>,
    outputs: usize,
    data: Vec<u16>,
}

impl Clut {
    fn eval(&self, x: &[f32], out: &mut [f32]) {
        interpolate(&self.grid, x, self.outputs, &|i| self.data[i] as f32 / 65535.0, out);
    }
}

/// Interpolates in a table of `outputs` values at each point of a grid, `grid[k]` points (2 or
/// more) along input k, the first input varying least rapidly. As colour engines do: the last
/// three inputs by the tetrahedron of their cube that holds `x` (the cube cut into six along its
/// diagonal; fewer inputs by their line or triangle), each input before them linearly between
/// two such.
fn interpolate(grid: &[usize], x: &[f32], outputs: usize, get: &dyn Fn(usize) -> f32, out: &mut [f32]) {
    let n = grid.len().min(15);
    let (mut base, mut frac, mut stride) = (0usize, [0f32; 15], [0usize; 15]);
    let mut s = outputs;
    for k in (0..n).rev() {
        stride[k] = s;
        s *= grid[k];
    }
    for k in 0..n {
        let g = grid[k].max(2);
        let v = if x[k].is_nan() { 0.0 } else { x[k].clamp(0.0, 1.0) };
        let at = v * (g - 1) as f32;
        let i = (at as usize).min(g - 2);
        base += i * stride[k];
        frac[k] = at - i as f32;
    }
    for v in out.iter_mut().take(outputs) {
        *v = 0.0;
    }
    let lead = n.saturating_sub(3);
    // the simplex's inputs, the largest fraction first
    let mut order = [0usize; 3];
    let m = n - lead;
    for (i, o) in order.iter_mut().enumerate().take(m) {
        *o = lead + i;
    }
    order[..m].sort_by(|&a, &b| frac[b].total_cmp(&frac[a]));
    for corner in 0..1usize << lead {
        let (mut w, mut at) = (1.0f32, base);
        for k in 0..lead {
            let up = corner >> (lead - 1 - k) & 1;
            w *= if up == 1 { frac[k] } else { 1.0 - frac[k] };
            at += up * stride[k];
        }
        if w == 0.0 {
            continue;
        }
        // from the cell's first corner, one input up at a time: each corner's weight is the
        // fraction before it less its own
        for step in 0..=m {
            if step > 0 {
                at += stride[order[step - 1]];
            }
            let hi = if step == 0 { 1.0 } else { frac[order[step - 1]] };
            let lo = if step < m { frac[order[step]] } else { 0.0 };
            let weight = w * (hi - lo);
            if weight != 0.0 {
                for (o, v) in out.iter_mut().enumerate().take(outputs) {
                    *v += weight * get(at + o);
                }
            }
        }
    }
}

/// How a table's PCS values (0..1) are the PCS's own.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pcs {
    /// XYZ: 1.0 is 0x8000 of 0xFFFF (u1Fixed15)
    Xyz,
    /// CIELAB of lutAToB (L 0..100 over 0..0xFFFF, a and b -128..127 over 0..0xFFFF)
    Lab,
    /// CIELAB of lut16 (the legacy encoding: L 0..100 over 0..0xFF00)
    Lab16,
    /// CIELAB of lut8 (L 0..100 over 0..255, a and b -128..127)
    Lab8,
}

/// AToB0 as one pipeline: A curves, CLUT, M curves, matrix (with offsets), B curves.
#[derive(Debug, Clone)]
struct Lut {
    a: Vec<Curve>,
    clut: Option<Clut>,
    m: Vec<Curve>,
    matrix: Option<[f32; 12]>,
    b: Vec<Curve>,
    pcs: Pcs,
}

#[derive(Debug, Clone)]
enum ToPcs {
    /// RGB colorants (the columns) and their tone curves
    Matrix([Curve; 3], [[f32; 3]; 3]),
    /// a grey tone curve: Y of the D50 white
    Gray(Curve),
    Lut(Box<Lut>),
}

/// A profile, ready to turn its device's colours to sRGB.
#[derive(Debug, Clone)]
pub struct Profile {
    pub space: Space,
    to_pcs: ToPcs,
    /// samples of 16..235 for black..white (video's narrow range), for a profile made from H.273's
    /// code points
    narrow: bool,
}

/// A transfer function of a profile made from primaries and a white ([`Profile::from_primaries`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Transfer {
    /// sRGB's (IEC 61966-2-1)
    Srgb,
    /// BT.709's and BT.2020's, its inverse
    Bt709,
    /// a plain power: the sample is the light to 1 / gamma
    Gamma(f32),
    Linear,
}

const D50: [f32; 3] = [0.9642, 1.0, 0.8249];

fn be16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn s15(b: &[u8], at: usize) -> Option<f32> {
    be32(b, at).map(|v| v as i32 as f32 / 65536.0)
}

/// A curve (curv or para) at the start of `b`, and the bytes it takes.
fn curve(b: &[u8]) -> Option<(Curve, usize)> {
    match b.get(0..4)? {
        b"curv" => {
            let n = be32(b, 8)? as usize;
            let len = 12usize.checked_add(n.checked_mul(2)?)?;
            let c = match n {
                0 => Curve::Identity,
                1 => Curve::Gamma(be16(b, 12)? as f32 / 256.0),
                _ => Curve::Table((0..n).map(|i| be16(b, 12 + 2 * i)).collect::<Option<_>>()?),
            };
            b.get(..len)?;
            Some((c, len))
        }
        b"para" => {
            let kind = be16(b, 8)?;
            let count = [1, 3, 4, 5, 7].get(kind as usize).copied()?;
            let mut p = [0f32; 7];
            for (i, v) in p.iter_mut().enumerate().take(count) {
                *v = s15(b, 12 + 4 * i)?;
            }
            // a of 0 has no meaning where it divides
            if matches!(kind, 1 | 2) && p[1] == 0.0 {
                return None;
            }
            Some((Curve::Param(kind, p), 12 + 4 * count))
        }
        _ => None,
    }
}

/// `n` curves one after another, each on a four-byte boundary.
fn curves(b: &[u8], n: usize) -> Option<Vec<Curve>> {
    let mut at = 0usize;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let (c, len) = curve(b.get(at..)?)?;
        out.push(c);
        at = at.checked_add(len)?.checked_add(3)? & !3;
    }
    Some(out)
}

/// lut8 (mft1) and lut16 (mft2), Tables 40 and 41.
fn mft(b: &[u8], wide: bool, pcs_lab: bool) -> Option<Lut> {
    let (i, o, g) = (*b.get(8)? as usize, *b.get(9)? as usize, *b.get(10)? as usize);
    if !(1..=8).contains(&i) || o != 3 || g < 2 {
        return None;
    }
    let (n, m, at) = if wide { (be16(b, 48)? as usize, be16(b, 50)? as usize, 52) } else { (256, 256, 48) };
    if !(2..=4096).contains(&n) || !(2..=4096).contains(&m) {
        return None;
    }
    let size = if wide { 2 } else { 1 };
    let read = |at: usize| -> Option<u16> {
        if wide {
            be16(b, at)
        } else {
            b.get(at).map(|&v| v as u16 * 257)
        }
    };
    let cells = g.checked_pow(i as u32)?.checked_mul(o)?;
    let need = at + (n * i + cells + m * o) * size;
    if need > b.len() {
        return None;
    }
    let table = |from: usize, k: usize| -> Option<Curve> { Some(Curve::Table((0..k).map(|e| read(from + e * size)).collect::<Option<_>>()?)) };
    let a = (0..i).map(|c| table(at + c * n * size, n)).collect::<Option<Vec<_>>>()?;
    let clut_at = at + n * i * size;
    let data = (0..cells).map(|e| read(clut_at + e * size)).collect::<Option<Vec<_>>>()?;
    let out_at = clut_at + cells * size;
    let bc = (0..o).map(|c| table(out_at + c * m * size, m)).collect::<Option<Vec<_>>>()?;
    let pcs = match (pcs_lab, wide) {
        (false, _) => Pcs::Xyz,
        (true, true) => Pcs::Lab16,
        (true, false) => Pcs::Lab8,
    };
    Some(Lut { a, clut: Some(Clut { grid: vec![g; i], outputs: o, data }), m: Vec::new(), matrix: None, b: bc, pcs })
}

/// lutAToBType (mAB), Table 45.
fn mab(b: &[u8], pcs_lab: bool) -> Option<Lut> {
    let (i, o) = (*b.get(8)? as usize, *b.get(9)? as usize);
    if !(1..=8).contains(&i) || o != 3 {
        return None;
    }
    let off = |at: usize| -> Option<usize> { be32(b, at).map(|v| v as usize) };
    let (ob, omat, om, oclut, oa) = (off(12)?, off(16)?, off(20)?, off(24)?, off(28)?);
    if ob == 0 {
        return None;
    }
    let bc = curves(b.get(ob..)?, o)?;
    let matrix = if omat != 0 {
        let mut m = [0f32; 12];
        for (k, v) in m.iter_mut().enumerate() {
            *v = s15(b, omat + 4 * k)?;
        }
        Some(m)
    } else {
        None
    };
    let m = if om != 0 { curves(b.get(om..)?, o)? } else { Vec::new() };
    let clut = if oclut != 0 {
        let c = b.get(oclut..)?;
        let grid: Vec<usize> = c.get(..i)?.iter().map(|&g| g as usize).collect();
        if grid.iter().any(|&g| g < 2) {
            return None;
        }
        let precision = *c.get(16)? as usize;
        if precision != 1 && precision != 2 {
            return None;
        }
        let cells = grid.iter().try_fold(o, |acc, &g| acc.checked_mul(g))?;
        c.get(20..20usize.checked_add(cells.checked_mul(precision)?)?)?;
        let data = (0..cells)
            .map(|e| if precision == 2 { be16(c, 20 + 2 * e) } else { c.get(20 + e).map(|&v| v as u16 * 257) })
            .collect::<Option<Vec<_>>>()?;
        Some(Clut { grid, outputs: o, data })
    } else {
        None
    };
    let a = if oa != 0 { curves(b.get(oa..)?, i)? } else { Vec::new() };
    // without a CLUT, the input goes straight on: as many in as out
    if clut.is_none() && i != o {
        return None;
    }
    Some(Lut { a, clut, m, matrix, b: bc, pcs: if pcs_lab { Pcs::Lab } else { Pcs::Xyz } })
}

/// The largest profile read (a CMYK profile of 33^4 grid points at 16 bits is under 8 MiB).
const MOST: usize = 64 << 20;

impl Profile {
    /// Reads a profile; None when it is not one this can use (not whole, not grey, RGB or CMYK
    /// into XYZ or CIELAB, or without what turns its colours to the PCS).
    pub fn read(p: &[u8]) -> Option<Profile> {
        if p.len() < 132 || p.len() > MOST || p.get(36..40)? != b"acsp" {
            return None;
        }
        let size = (be32(p, 0)? as usize).min(p.len());
        let p = &p[..size];
        let space = match p.get(16..20)? {
            b"GRAY" => Space::Gray,
            b"RGB " => Space::Rgb,
            b"CMYK" => Space::Cmyk,
            _ => return None,
        };
        let lab = match p.get(20..24)? {
            b"XYZ " => false,
            b"Lab " => true,
            _ => return None,
        };
        let count = be32(p, 128)? as usize;
        if count > (size - 132) / 12 {
            return None;
        }
        let tag = |sig: &[u8; 4]| -> Option<&[u8]> {
            (0..count).find_map(|k| {
                let e = 132 + 12 * k;
                if p.get(e..e + 4)? != sig {
                    return None;
                }
                let (off, len) = (be32(p, e + 4)? as usize, be32(p, e + 8)? as usize);
                p.get(off..off.checked_add(len)?)
            })
        };
        let lut = tag(b"A2B0").and_then(|t| match t.get(0..4)? {
            b"mft1" => mft(t, false, lab),
            b"mft2" => mft(t, true, lab),
            b"mAB " => mab(t, lab),
            _ => None,
        });
        let lut = lut.filter(|l| {
            let inputs = l.clut.as_ref().map_or(l.a.len().max(l.b.len()), |c| c.grid.len());
            inputs == space.channels() && (l.a.is_empty() || l.a.len() == inputs)
        });
        let to_pcs = if let Some(l) = lut {
            ToPcs::Lut(Box::new(l))
        } else {
            match space {
                Space::Gray => ToPcs::Gray(curve(tag(b"kTRC")?)?.0),
                Space::Rgb if !lab => {
                    let xyz = |sig: &[u8; 4]| -> Option<[f32; 3]> {
                        let t = tag(sig)?;
                        (t.get(0..4)? == b"XYZ ").then_some(())?;
                        Some([s15(t, 8)?, s15(t, 12)?, s15(t, 16)?])
                    };
                    let (r, g, b) = (xyz(b"rXYZ")?, xyz(b"gXYZ")?, xyz(b"bXYZ")?);
                    let trc = |sig: &[u8; 4]| curve(tag(sig)?).map(|c| c.0);
                    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
                    ToPcs::Matrix([trc(b"rTRC")?, trc(b"gTRC")?, trc(b"bTRC")?], m)
                }
                _ => return None,
            }
        };
        Some(Profile { space, to_pcs, narrow: false })
    }

    /// The profile of RGB of these primaries and this white (CIE 1931 x, y), the samples turned
    /// to light by `transfer`: as PNG's cHRM and gAMA, or H.273's code points, give them. None for
    /// numbers that make no colours (a primary or white of y 0, primaries in a line).
    pub fn from_primaries(white: [f32; 2], primaries: [[f32; 2]; 3], transfer: Transfer, narrow: bool) -> Option<Profile> {
        let xyz = |[x, y]: [f32; 2]| -> Option<[f64; 3]> {
            let (x, y) = (x as f64, y as f64);
            (y > 1e-6 && (0.0..=1.0).contains(&x) && y <= 1.0).then(|| [x / y, 1.0, (1.0 - x - y) / y])
        };
        let w = xyz(white)?;
        let p = [xyz(primaries[0])?, xyz(primaries[1])?, xyz(primaries[2])?];
        // the primaries as columns, scaled so that all three together are the white
        let m = [0, 1, 2].map(|r| [p[0][r], p[1][r], p[2][r]]);
        let s = solve(m, w)?;
        let rgb = [0, 1, 2].map(|r| [m[r][0] * s[0], m[r][1] * s[1], m[r][2] * s[2]]);
        // to D50 by the Bradford transform (ICC.1 Annex E)
        let a = bradford(w)?;
        let d50 = [0, 1, 2].map(|r| [0, 1, 2].map(|c| (0..3).map(|k| a[r][k] * rgb[k][c]).sum::<f64>() as f32));
        let curve = match transfer {
            Transfer::Srgb => Curve::Param(3, [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.040_45, 0.0, 0.0]),
            Transfer::Bt709 => Curve::Param(3, [1.0 / 0.45, 1.0 / 1.099, 0.099 / 1.099, 1.0 / 4.5, 0.081, 0.0, 0.0]),
            Transfer::Gamma(g) if g.is_finite() && g > 0.0 && g < 16.0 => Curve::Gamma(g),
            Transfer::Gamma(_) => return None,
            Transfer::Linear => Curve::Identity,
        };
        Some(Profile { space: Space::Rgb, to_pcs: ToPcs::Matrix([curve.clone(), curve.clone(), curve], d50), narrow })
    }

    /// The profile H.273's colour primaries and transfer function name (as PNG's cICP and other
    /// formats give them), when they are of standard dynamic range and RGB (matrix 0); None for
    /// others (PQ and HLG among them).
    pub fn from_code_points(primaries: u8, transfer: u8, matrix: u8, full_range: bool) -> Option<Profile> {
        if matrix != 0 {
            return None;
        }
        const D65: [f32; 2] = [0.3127, 0.3290];
        let (white, p) = match primaries {
            1 => (D65, [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]]),
            4 => ([0.310, 0.316], [[0.67, 0.33], [0.21, 0.71], [0.14, 0.08]]),
            5 => (D65, [[0.64, 0.33], [0.29, 0.60], [0.15, 0.06]]),
            6 | 7 => (D65, [[0.630, 0.340], [0.310, 0.595], [0.155, 0.070]]),
            9 => (D65, [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]]),
            11 => ([0.314, 0.351], [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]]),
            12 => (D65, [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]]),
            _ => return None,
        };
        let t = match transfer {
            1 | 6 | 14 | 15 => Transfer::Bt709,
            4 => Transfer::Gamma(2.2),
            5 => Transfer::Gamma(2.8),
            8 => Transfer::Linear,
            13 => Transfer::Srgb,
            _ => return None,
        };
        Profile::from_primaries(white, p, t, !full_range)
    }

    /// Device colours (each 0..1) to XYZ under D50.
    fn xyz(&self, d: &[f32]) -> [f32; 3] {
        match &self.to_pcs {
            ToPcs::Gray(c) => {
                let y = c.eval(d[0]);
                [D50[0] * y, y, D50[2] * y]
            }
            ToPcs::Matrix(c, m) => {
                let l = [c[0].eval(d[0]), c[1].eval(d[1]), c[2].eval(d[2])];
                [0, 1, 2].map(|r| m[r][0] * l[0] + m[r][1] * l[1] + m[r][2] * l[2])
            }
            ToPcs::Lut(l) => {
                let shaper = l.shaper();
                let mut x = [0f32; 8];
                let n = d.len().min(8);
                for k in 0..n {
                    x[k] = shaper.get(k).map_or(d[k], |c| c.eval(d[k]));
                }
                l.rest(&x[..n])
            }
        }
    }

    /// [`Profile::xyz`] of inputs already turned by the curves a table profile turns each input
    /// by first ([`Lut::shaper`]).
    fn xyz_shaped(&self, x: &[f32]) -> [f32; 3] {
        match &self.to_pcs {
            ToPcs::Lut(l) => l.rest(x),
            _ => self.xyz(x),
        }
    }
}

impl Lut {
    fn shaper(&self) -> &[Curve] {
        if !self.a.is_empty() {
            &self.a
        } else if self.clut.is_none() {
            &self.m
        } else {
            &[]
        }
    }

    /// What follows the shaper: the CLUT, the M curves (when the A curves were the shaper), the
    /// matrix, the B curves, the PCS's encoding.
    fn rest(&self, x: &[f32]) -> [f32; 3] {
        let l = self;
        let mut v = [0f32; 3];
        match &l.clut {
            Some(c) => c.eval(x, &mut v),
            None => v.copy_from_slice(&x[..3]),
        }
        if !l.m.is_empty() && l.clut.is_some() {
            v = [l.m[0].eval(v[0]), l.m[1].eval(v[1]), l.m[2].eval(v[2])];
        }
        if let Some(e) = l.matrix {
            v = [0, 1, 2].map(|r| (e[3 * r] * v[0] + e[3 * r + 1] * v[1] + e[3 * r + 2] * v[2] + e[9 + r]).clamp(0.0, 1.0));
        }
        v = [l.b[0].eval(v[0]), l.b[1].eval(v[1]), l.b[2].eval(v[2])];
        match l.pcs {
            Pcs::Xyz => v.map(|c| c * 65535.0 / 32768.0),
            Pcs::Lab => lab_xyz(v[0] * 100.0, v[1] * 255.0 - 128.0, v[2] * 255.0 - 128.0),
            Pcs::Lab16 => {
                let s = 65535.0 / 65280.0;
                lab_xyz(v[0] * s * 100.0, v[1] * s * 255.0 - 128.0, v[2] * s * 255.0 - 128.0)
            }
            Pcs::Lab8 => lab_xyz(v[0] * 100.0, v[1] * 255.0 - 128.0, v[2] * 255.0 - 128.0),
        }
    }
}

/// `m` x = `v`, by Cramer's rule; None when `m` has no inverse.
fn solve(m: [[f64; 3]; 3], v: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let d = det(m);
    if d.abs() < 1e-9 || !d.is_finite() {
        return None;
    }
    Some([0, 1, 2].map(|c| {
        let mut k = m;
        for r in 0..3 {
            k[r][c] = v[r];
        }
        det(k) / d
    }))
}

/// The Bradford transform of colours under the white `w` (XYZ, Y = 1) to D50 (ICC.1 E.3).
fn bradford(w: [f64; 3]) -> Option<[[f64; 3]; 3]> {
    const B: [[f64; 3]; 3] = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let cone = |v: [f64; 3]| [0, 1, 2].map(|r| (0..3).map(|k| B[r][k] * v[k]).sum::<f64>());
    let (s, d) = (cone(w), cone([0.9642, 1.0, 0.8249]));
    if s.iter().any(|v| v.abs() < 1e-9) {
        return None;
    }
    // B^-1 * diag(d / s) * B, B^-1 by solving for each column
    let inv: Vec<[f64; 3]> = (0..3).map(|c| solve(B, [0, 1, 2].map(|r| if r == c { 1.0 } else { 0.0 }))).collect::<Option<_>>()?;
    let binv = [0, 1, 2].map(|r| [inv[0][r], inv[1][r], inv[2][r]]);
    Some([0, 1, 2].map(|r| [0, 1, 2].map(|c| (0..3).map(|k| binv[r][k] * d[k] / s[k] * B[k][c]).sum())))
}

/// CIELAB to XYZ under D50 (CIE 15).
fn lab_xyz(l: f32, a: f32, b: f32) -> [f32; 3] {
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let f = |t: f32| if t > 6.0 / 29.0 { t * t * t } else { 3.0 * (6.0f32 / 29.0).powi(2) * (t - 4.0 / 29.0) };
    [D50[0] * f(fx), D50[1] * f(fy), D50[2] * f(fz)]
}

/// XYZ under D50 to linear sRGB: the inverse of sRGB's colorants adapted to D50 (as sRGB's
/// profile gives them, IEC 61966-2-1 with the Bradford adaptation).
fn xyz_srgb(x: [f32; 3]) -> [f32; 3] {
    const M: [[f64; 3]; 3] = [[0.436_074_7, 0.385_064_9, 0.143_080_4], [0.222_504_5, 0.716_878_6, 0.060_616_9], [0.013_932_2, 0.097_104_5, 0.714_173_3]];
    // the inverse, once (3x3 by cofactors)
    let det = M[0][0] * (M[1][1] * M[2][2] - M[1][2] * M[2][1]) - M[0][1] * (M[1][0] * M[2][2] - M[1][2] * M[2][0]) + M[0][2] * (M[1][0] * M[2][1] - M[1][1] * M[2][0]);
    let c = |r: usize, k: usize| {
        let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
        let (k1, k2) = ((k + 1) % 3, (k + 2) % 3);
        (M[r1][k1] * M[r2][k2] - M[r1][k2] * M[r2][k1]) / det
    };
    let x = x.map(|v| v as f64);
    [0, 1, 2].map(|r| (c(0, r) * x[0] + c(1, r) * x[1] + c(2, r) * x[2]) as f32)
}

/// Linear light 0..1 to 8-bit sRGB, by a table of 4096 steps (in the dark, where the curve is
/// steep, by the formula).
#[derive(Clone)]
struct Encode([u8; 4097]);

impl Encode {
    fn new() -> Encode {
        let mut t = [0u8; 4097];
        for (i, v) in t.iter_mut().enumerate() {
            *v = srgb8(i as f32 / 4096.0);
        }
        Encode(t)
    }

    fn get(&self, v: f32) -> u8 {
        if v.is_nan() || v <= 0.0 {
            0
        } else if v < 0.02 {
            srgb8(v)
        } else {
            self.0[((v.min(1.0) * 4096.0 + 0.5) as usize).min(4096)]
        }
    }
}

/// The sRGB curve on both sides of 0 and past 1 (as scRGB extends it).
fn srgb_signed(v: f32) -> f32 {
    if v.is_nan() {
        return 0.0;
    }
    let a = v.abs().min(64.0);
    let e = if a <= 0.003_130_8 { 12.92 * a } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 };
    e.copysign(v)
}

fn srgb8(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let e = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (e * 255.0 + 0.5) as u8
}

/// A profile made ready to turn many pixels: tables for a matrix profile, a grid of sRGB for a
/// table (LUT) or CMYK profile, nothing at all for a profile of sRGB itself.
#[derive(Clone)]
pub struct Transform {
    kind: Kind,
}

#[derive(Clone)]
enum Kind {
    /// the profile is sRGB (within one step of 255 everywhere): the colours stay
    Same,
    Gray(Box<[u8; 256]>),
    /// each channel's curve as 256 linear values, then one matrix to linear sRGB
    Matrix(Box<[[f32; 256]; 3]>, [[f32; 3]; 3], Encode),
    /// sRGB (encoded, 0..1) at `n` points along each of `inputs` axes
    /// (`steps[k][v]`: where input k's value v starts in `data` and how far it is past that)
    Grid { n: usize, inputs: usize, data: std::sync::Arc<[f32]>, steps: Box<[[(u32, f32); 256]; 4]>, enc: Encode },
    /// a table profile without a CLUT (curves, matrix, curves): each channel's first curve as 256
    /// values, then the rest of the profile, exactly
    Shaper(Box<[[f32; 256]; 3]>, Box<Profile>, Encode),
}

/// How many colours [`Transform::apply`] keeps for a grid or a table profile (2^MEMO_BITS).
const MEMO_BITS: u32 = 12;
const MEMO: usize = 1 << MEMO_BITS;

/// What a kept transform's key is ([`Transform::kept`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Made {
    /// an ICC profile's whole bytes
    Icc,
    /// a PNG's colour chunks, as `png_key` in lib.rs writes them
    Png,
    /// an AVIF's or HEIC's colour primaries and transfer
    CodePoints,
}

impl Transform {
    pub fn new(p: &Profile) -> Transform {
        let enc = Encode::new();
        let kind = match (&p.to_pcs, p.space) {
            (ToPcs::Gray(_), _) | (_, Space::Gray) => {
                let mut t = Box::new([0u8; 256]);
                for (v, o) in t.iter_mut().enumerate() {
                    let x = p.xyz(&[v as f32 / 255.0]);
                    *o = enc.get(xyz_srgb(x)[1]);
                }
                if t.iter().enumerate().all(|(v, &o)| (o as i32 - v as i32).abs() <= 1) {
                    Kind::Same
                } else {
                    Kind::Gray(t)
                }
            }
            (ToPcs::Matrix(c, m), _) => {
                let mut lin = Box::new([[0f32; 256]; 3]);
                for (k, t) in lin.iter_mut().enumerate() {
                    for (v, o) in t.iter_mut().enumerate() {
                        let x = if p.narrow { (v as f32 - 16.0) / 219.0 } else { v as f32 / 255.0 };
                        *o = c[k].eval(x);
                    }
                }
                // the profile's colorants, then sRGB's inverse: one matrix
                let cols = [0, 1, 2].map(|k| xyz_srgb([m[0][k], m[1][k], m[2][k]]));
                let all = [0, 1, 2].map(|r| [cols[0][r], cols[1][r], cols[2][r]]);
                Kind::Matrix(lin, all, enc)
            }
            (ToPcs::Lut(l), Space::Rgb) if l.clut.is_none() && l.shaper().len() == 3 => {
                let mut t = Box::new([[0f32; 256]; 3]);
                for (k, c) in l.shaper().iter().enumerate() {
                    for (v, o) in t[k].iter_mut().enumerate() {
                        *o = c.eval(v as f32 / 255.0);
                    }
                }
                Kind::Shaper(t, Box::new(p.clone()), enc)
            }
            _ => {
                let inputs = p.space.channels();
                let n: usize = if inputs == 4 { 17 } else { 33 };
                let count = n.pow(inputs as u32);
                let mut data = Vec::with_capacity(count * 3);
                for i in 0..count {
                    let mut d = [0f32; 4];
                    let mut r = i;
                    for k in (0..inputs).rev() {
                        d[k] = (r % n) as f32 / (n - 1) as f32;
                        r /= n;
                    }
                    // unclipped (past black and white too), so a colour near the edge of
                    // sRGB's gamut is not pulled in by a neighbour clipped before interpolating
                    let s = xyz_srgb(p.xyz(&d[..inputs]));
                    data.extend(if inputs == 4 { s } else { s.map(srgb_signed) });
                }
                let mut steps = Box::new([[(0u32, 0f32); 256]; 4]);
                for k in 0..inputs {
                    let stride = 3 * n.pow((inputs - 1 - k) as u32);
                    for (v, s) in steps[k].iter_mut().enumerate() {
                        let at = v as f32 / 255.0 * (n - 1) as f32;
                        let i = (at as usize).min(n - 2);
                        *s = ((i * stride) as u32, at - i as f32);
                    }
                }
                Kind::Grid { n, inputs, data: data.into(), steps, enc }
            }
        };
        let t = Transform { kind };
        if p.space == Space::Rgb && t.is_srgb() {
            return Transform { kind: Kind::Same };
        }
        t
    }

    /// [`Transform::new`] of the profile `icc` holds (`None` when it is not one read here), kept
    /// for the next picture with the same profile: a table or CMYK profile's grid takes 10-40 ms
    /// to make (17^4 points through the profile), and a page often shows many pictures of one
    /// camera's or one press's profile. The last few kept (`KEPT`), each by its whole bytes.
    pub fn of_icc(icc: &[u8]) -> Option<Transform> {
        Transform::kept(Made::Icc, icc, || Profile::read(icc).map(|p| Transform::new(&p)))
    }

    /// What `make` gives, kept for the next picture whose colours are told by the same `key`
    /// (of the kind `made`, so keys of two kinds never meet): [`Transform::of_icc`]'s cache for
    /// the other ways a picture names its colours (a PNG's cICP, gAMA and cHRM, an AVIF's nclx),
    /// whose profiles can need a grid too. `make` is called only when the key is not kept, and must
    /// give the same transform for the same key. Only a grid is kept, the last `KEPT`.
    pub fn kept(made: Made, key: &[u8], make: impl FnOnce() -> Option<Transform>) -> Option<Transform> {
        use std::sync::{Arc, Mutex};
        const KEPT: usize = 4;
        type Kept = Vec<(Made, Arc<[u8]>, Option<Transform>)>;
        static CACHE: Mutex<Kept> = Mutex::new(Vec::new());
        if let Ok(mut c) = CACHE.lock() {
            if let Some(i) = c.iter().position(|(m, k, _)| *m == made && &k[..] == key) {
                let hit = c.remove(i);
                let t = hit.2.clone();
                c.push(hit);
                return t;
            }
        }
        let t = make();
        // only what was slow to make is kept (a matrix profile is made in microseconds)
        if matches!(t, Some(Transform { kind: Kind::Grid { .. } })) {
            if let Ok(mut c) = CACHE.lock() {
                if c.len() >= KEPT {
                    c.remove(0);
                }
                c.push((made, Arc::from(key), t.clone()));
            }
        }
        t
    }

    /// Whether it turns every colour of a 9 x 9 x 9 grid to itself, within one step.
    fn is_srgb(&self) -> bool {
        (0..729).all(|i| {
            let c = [i / 81, i / 9 % 9, i % 9].map(|v| (v * 255 / 8) as u8);
            let o = self.rgb(c);
            (0..3).all(|k| (o[k] as i32 - c[k] as i32).abs() <= 1)
        })
    }

    /// Whether it changes nothing.
    pub fn is_same(&self) -> bool {
        matches!(self.kind, Kind::Same)
    }

    fn rgb(&self, c: [u8; 3]) -> [u8; 3] {
        match &self.kind {
            Kind::Same => c,
            Kind::Gray(t) => [t[c[0] as usize], t[c[1] as usize], t[c[2] as usize]],
            Kind::Matrix(lin, m, enc) => {
                let l = [lin[0][c[0] as usize], lin[1][c[1] as usize], lin[2][c[2] as usize]];
                [0, 1, 2].map(|r| enc.get(m[r][0] * l[0] + m[r][1] * l[1] + m[r][2] * l[2]))
            }
            Kind::Grid { .. } => self.grid(&c),
            Kind::Shaper(t, p, enc) => {
                let x = [t[0][c[0] as usize], t[1][c[1] as usize], t[2][c[2] as usize]];
                xyz_srgb(p.xyz_shaped(&x)).map(|v| enc.get(v))
            }
        }
    }

    /// The grid's colour at `c`, interpolated as [`interpolate`] does (written out for three
    /// and four inputs: these are every pixel of a picture).
    fn grid(&self, c: &[u8]) -> [u8; 3] {
        let Kind::Grid { n, inputs, data, steps, enc } = &self.kind else { return [0; 3] };
        let n = *n;
        // the strides of the last three inputs
        let (sx, sy, sz) = (3 * n * n, 3 * n, 3);
        let tetra = |base: usize, c: &[u8], k: usize| -> [f32; 3] {
            let (ox, fx) = steps[k][c[0] as usize];
            let (oy, fy) = steps[k + 1][c[1] as usize];
            let (oz, fz) = steps[k + 2][c[2] as usize];
            let at = base + (ox + oy + oz) as usize;
            // the corners walked, the largest fraction's input first (ICC engines' six tetrahedra)
            let (d1, d2, f1, f2, f3) = if fx >= fy {
                if fy >= fz {
                    (sx, sx + sy, fx, fy, fz)
                } else if fx >= fz {
                    (sx, sx + sz, fx, fz, fy)
                } else {
                    (sz, sz + sx, fz, fx, fy)
                }
            } else if fx >= fz {
                (sy, sy + sx, fy, fx, fz)
            } else if fy >= fz {
                (sy, sy + sz, fy, fz, fx)
            } else {
                (sz, sz + sy, fz, fy, fx)
            };
            let d3 = sx + sy + sz;
            let v = |o: usize, i: usize| data[at + o + i];
            [0, 1, 2].map(|i| v(0, i) + f1 * (v(d1, i) - v(0, i)) + f2 * (v(d2, i) - v(d1, i)) + f3 * (v(d3, i) - v(d2, i)))
        };
        if *inputs == 4 {
            // linearly in the first input between the two tetrahedra of the other three
            let (o0, f0) = steps[0][c[0] as usize];
            let a = tetra(o0 as usize, &c[1..], 1);
            let b = tetra(o0 as usize + 3 * n * n * n, &c[1..], 1);
            return [0, 1, 2].map(|i| enc.get(a[i] + f0 * (b[i] - a[i])));
        }
        if *inputs != 3 {
            let mut x = [0f32; 4];
            for (k, &v) in c.iter().enumerate().take(*inputs) {
                x[k] = v as f32 / 255.0;
            }
            let mut out = [0f32; 3];
            interpolate(&[n; 4][..*inputs], &x[..*inputs], 3, &|i| data[i], &mut out);
            return out.map(|v| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8);
        }
        tetra(0, c, 0).map(|v| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8)
    }

    /// Turns the colours of `rgba` (straight, 8 bits) to sRGB. A grey profile on a picture that
    /// is not grey, or a CMYK one, changes nothing.
    pub fn apply(&self, rgba: &mut [u8]) {
        match &self.kind {
            Kind::Same => return,
            Kind::Gray(_) if rgba.chunks(4).any(|q| q[0] != q[1] || q[1] != q[2]) => return,
            Kind::Grid { inputs, .. } if *inputs != 3 => return,
            _ => {}
        }
        // a colour takes tens of nanoseconds to find (a grid's interpolation; a matrix profile's
        // dark colours a power each): the colours met are kept, 4096 of them by a hash of the
        // colour (a picture of a few thousand colours in many runs finds each once; a photo's
        // many colours mostly miss, a few nanoseconds each)
        if !matches!(self.kind, Kind::Gray(_)) {
            let mut memo = vec![(u32::MAX, [0u8; 3]); MEMO];
            for q in rgba.as_chunks_mut::<4>().0 {
                let key = (q[0] as u32) << 16 | (q[1] as u32) << 8 | q[2] as u32;
                let slot = (key.wrapping_mul(0x9E37_79B1) >> (32 - MEMO_BITS)) as usize;
                let out = if memo[slot].0 == key {
                    memo[slot].1
                } else {
                    let o = self.rgb([q[0], q[1], q[2]]);
                    memo[slot] = (key, o);
                    o
                };
                q[..3].copy_from_slice(&out);
            }
            return;
        }
        let mut last: Option<([u8; 3], [u8; 3])> = None;
        for q in rgba.as_chunks_mut::<4>().0 {
            let key = [q[0], q[1], q[2]];
            let out = match last {
                Some((k, o)) if k == key => o,
                _ => {
                    let o = self.rgb(key);
                    last = Some((key, o));
                    o
                }
            };
            q[..3].copy_from_slice(&out);
        }
    }

    /// C, M, Y, K (each 0..255, 255 the most ink) as sRGB, by a CMYK profile; None for another.
    pub fn cmyk(&self, c: [u8; 4]) -> Option<[u8; 3]> {
        match &self.kind {
            Kind::Grid { inputs: 4, .. } => Some(self.grid(&c)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgbs_own_colorants_give_srgb_back() {
        // a matrix/TRC profile of sRGB's own colorants and a gamma of 1 turns linear light to sRGB
        let m = [[0.436_074_7, 0.385_064_9, 0.143_080_4], [0.222_504_5, 0.716_878_6, 0.060_616_9], [0.013_932_2, 0.097_104_5, 0.714_173_3]];
        let p = Profile { space: Space::Rgb, to_pcs: ToPcs::Matrix([Curve::Identity, Curve::Identity, Curve::Identity], m), narrow: false };
        for v in [0.0f32, 0.1, 0.5, 1.0] {
            let s = xyz_srgb(p.xyz(&[v, v, v]));
            assert!(s.iter().all(|c| (c - v).abs() < 1e-4), "{v}: {s:?}");
        }
        // CIELAB white and black
        let w = lab_xyz(100.0, 0.0, 0.0);
        assert!((w[0] - D50[0]).abs() < 1e-5 && (w[1] - 1.0).abs() < 1e-5);
        assert_eq!(lab_xyz(0.0, 0.0, 0.0)[1], 0.0);
    }

    #[test]
    fn curves_as_the_spec_gives_them() {
        assert_eq!(Curve::Gamma(2.0).eval(0.5), 0.25);
        assert_eq!(Curve::Table(vec![0, 65535]).eval(0.25), 0.25);
        // sRGB's own function (type 3): its knee and white
        let s = Curve::Param(3, [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045, 0.0, 0.0]);
        assert!((s.eval(1.0) - 1.0).abs() < 1e-6 && (s.eval(0.04) - 0.04 / 12.92).abs() < 1e-6);
        // NaN and outside 0..1 clipped
        assert_eq!(Curve::Gamma(2.2).eval(f32::NAN), 0.0);
        assert_eq!(Curve::Identity.eval(3.0), 1.0);
    }

    #[test]
    fn what_is_not_a_whole_profile_is_not_used() {
        assert!(Profile::read(&[]).is_none());
        assert!(Profile::read(&[0u8; 200]).is_none());
        // a header that says acsp and a tag table larger than the profile
        let mut p = vec![0u8; 200];
        p[0..4].copy_from_slice(&200u32.to_be_bytes());
        p[16..20].copy_from_slice(b"RGB ");
        p[20..24].copy_from_slice(b"XYZ ");
        p[36..40].copy_from_slice(b"acsp");
        p[128..132].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Profile::read(&p).is_none());
        // a CLUT asking for 255^8 cells
        let mut t = vec![0u8; 60];
        t[0..4].copy_from_slice(b"mft2");
        t[8] = 8;
        t[9] = 3;
        t[10] = 255;
        t[48..50].copy_from_slice(&2u16.to_be_bytes());
        t[50..52].copy_from_slice(&2u16.to_be_bytes());
        assert!(mft(&t, true, false).is_none());
    }

    /// sRGB 8 bits back to linear light.
    fn linear(v: u8) -> f32 {
        let e = v as f32 / 255.0;
        if e <= 0.040_45 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) }
    }

    #[test]
    fn apply_is_rgb_pixel_by_pixel() {
        // grid, table and matrix profiles; colours repeated in runs and apart, many and few, so the
        // kept colours are hit, missed and overwritten
        let d = |n: &str| std::fs::read(format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        for name in ["icc_lut16_lab.png", "icc_p3_para.png"] {
            let t = Transform::new(&Profile::read(&crate::info(&d(name)).icc.unwrap()).unwrap());
            let mut seed = 5u32;
            let mut px: Vec<u8> = Vec::new();
            for i in 0..60_000u32 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let c = if i % 3 == 0 { [(seed >> 8) as u8, (seed >> 16) as u8, (seed >> 24) as u8] } else { [(i % 7) as u8 * 30, (i % 11) as u8 * 20, (i / 5000) as u8] };
                px.extend([c[0], c[1], c[2], (i % 256) as u8]);
            }
            let want: Vec<u8> = px.chunks(4).flat_map(|q| {
                let o = t.rgb([q[0], q[1], q[2]]);
                [o[0], o[1], o[2], q[3]]
            }).collect();
            t.apply(&mut px);
            assert!(px == want, "{name}");
        }
    }

    #[test]
    fn a_profile_seen_again_gives_the_same_transform() {
        let d = |n: &str| std::fs::read(format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        for name in ["icc_cmyk_lut8.tif", "icc_lut16_lab.png", "icc_p3_para.png"] {
            let icc = crate::info(&d(name)).icc.unwrap();
            let fresh = Transform::new(&Profile::read(&icc).unwrap());
            let (a, b) = (Transform::of_icc(&icc).unwrap(), Transform::of_icc(&icc).unwrap());
            let space = Profile::read(&icc).unwrap().space;
            for i in 0..4096u32 {
                let c = [(i * 37) as u8, ((i * 101) >> 3) as u8, (i * 7) as u8, (i >> 4) as u8];
                if space == Space::Cmyk {
                    assert_eq!(a.cmyk(c), fresh.cmyk(c), "{name}");
                    assert_eq!(b.cmyk(c), fresh.cmyk(c), "{name}");
                } else {
                    let c = [c[0], c[1], c[2]];
                    assert_eq!(a.rgb(c), fresh.rgb(c), "{name}");
                    assert_eq!(b.rgb(c), fresh.rgb(c), "{name}");
                }
            }
        }
        // what is not a profile is none, and kept as none
        assert!(Transform::of_icc(b"not a profile").is_none());
        assert!(Transform::of_icc(&[]).is_none());
    }

    #[test]
    fn the_grid_follows_the_profile() {
        // every pixel of the table profiles' test pictures through the grid and straight through
        // the profile: within a step, or else within 0.4 % of white in linear light (near black,
        // where sRGB's curve is steepest, that is up to 7 steps of 255)
        let d = |n: &str| std::fs::read(format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        for name in ["icc_lut16_lab.png", "icc_mab_clut.png", "icc_mab_matrix.png", "icc_cmyk_lut8.tif", "icc_cmyk_mab.tif"] {
            let b = d(name);
            let p = Profile::read(&crate::info(&b).icc.unwrap()).unwrap();
            let t = Transform::new(&p);
            let pixels: Vec<Vec<u8>> = if p.space == Space::Cmyk {
                // make_icc.py's CMYK picture, 48 x 40
                (0..48 * 40).map(|i| { let (x, y) = (i % 48, i / 48); vec![(x * 255 / 47) as u8, (y * 255 / 39) as u8, ((x * y) % 256) as u8, (((x + y) * 5) % 256) as u8] }).collect()
            } else {
                crate::decode_stored(&b, &crate::Limits::default()).unwrap().rgba.chunks(4).map(|q| q[..3].to_vec()).collect()
            };
            let (mut worst, mut steps) = (0f32, 0);
            for c in &pixels {
                let direct = xyz_srgb(p.xyz(&c.iter().map(|&v| v as f32 / 255.0).collect::<Vec<_>>())).map(srgb8);
                let grid = if p.space == Space::Cmyk { t.cmyk([c[0], c[1], c[2], c[3]]).unwrap() } else { t.rgb([c[0], c[1], c[2]]) };
                for k in 0..3 {
                    let d = (direct[k] as i32 - grid[k] as i32).abs();
                    steps = steps.max(d);
                    if d > 1 {
                        worst = worst.max((linear(direct[k]) - linear(grid[k])).abs());
                    }
                }
            }
            println!("{name}: {steps} steps, past one {worst:.4} of white");
            assert!(worst < 0.004, "{name}: {worst}");
        }
    }

    #[test]
    fn broken_profiles_are_refused_or_read_never_a_panic() {
        // every profile of the test pictures, changed at random: bytes, the fields that count and
        // point (set to 0, small, huge), cut short; each read, and those read evaluated at a few
        // colours (and one in 40 made a whole transform). PHAI_FUZZ_ROUNDS for more (default 3000).
        let d = |n: &str| std::fs::read(format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let names = ["icc_wide_gamma.png", "icc_p3_para.png", "icc_bt2020_table.png", "icc_gray.png", "icc_lut16_lab.png", "icc_mab_clut.png", "icc_mab_matrix.png", "icc_cmyk_lut8.tif", "icc_cmyk_mab.tif", "orient6.jpg"];
        let profiles: Vec<Vec<u8>> = names.iter().map(|n| crate::info(&d(n)).icc.unwrap()).collect();
        let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let (mut read, mut made) = (0, 0);
        for round in 0..rounds {
            let mut p = profiles[round % profiles.len()].clone();
            for _ in 0..1 + next() % 6 {
                let at = (next() as usize) % p.len();
                match next() % 5 {
                    0 => p[at] = next() as u8,
                    1 => {
                        // a count, offset or size: 4 bytes made 0, small, or huge
                        let v: u32 = [0, 1, 2, 3, 0xFF, 0xFFFF, 0x7FFF_FFFF, 0xFFFF_FFFF][next() as usize % 8];
                        let at = at & !3;
                        if at + 4 <= p.len() {
                            p[at..at + 4].copy_from_slice(&v.to_be_bytes());
                        }
                    }
                    2 => p.truncate(at.max(1)),
                    3 => {
                        // a tag table entry's offset or size (from byte 132, 12 bytes each)
                        let k = 132 + 12 * (next() as usize % 12) + 4 + 4 * (next() as usize % 2);
                        if k + 4 <= p.len() {
                            let v = next() as u32 % (p.len() as u32 * 2 + 8);
                            p[k..k + 4].copy_from_slice(&v.to_be_bytes());
                        }
                    }
                    _ => p[at] ^= 1 << (next() % 8),
                }
            }
            let Some(prof) = Profile::read(&p) else { continue };
            read += 1;
            for c in [[0u8, 0, 0, 0], [255, 255, 255, 255], [7, 130, 250, 33]] {
                let x: Vec<f32> = c[..prof.space.channels()].iter().map(|&v| v as f32 / 255.0).collect();
                let _ = xyz_srgb(prof.xyz(&x));
            }
            if round % 40 == 0 {
                let t = Transform::new(&prof);
                let mut px = vec![9u8, 200, 77, 255, 0, 0, 0, 255, 255, 255, 255, 255];
                t.apply(&mut px);
                let _ = t.cmyk([1, 2, 3, 4]);
                made += 1;
            }
        }
        println!("{rounds} profiles changed: {read} still read, {made} made a transform");
        assert!(read > 0);
    }

    #[test]
    fn profiles_from_their_numbers() {
        // sRGB's own primaries and curve are sRGB: nothing to do
        assert!(Transform::new(&Profile::from_code_points(1, 13, 0, true).unwrap()).is_same());
        // narrow range: 16 is black, 235 white
        let t = Transform::new(&Profile::from_code_points(1, 13, 0, false).unwrap());
        assert_eq!(t.rgb([16, 16, 16]), [0, 0, 0]);
        assert_eq!(t.rgb([235, 235, 235]), [255, 255, 255]);
        assert_eq!(t.rgb([5, 250, 128]), [0, 255, 130]);
        // P3's red is redder than sRGB can show: its green and blue go below 0
        let t = Transform::new(&Profile::from_code_points(12, 13, 0, true).unwrap());
        assert_eq!(t.rgb([255, 0, 0])[1..], [0, 0]);
        // PQ, HLG, a matrix other than RGB, unknown primaries: not here
        assert!(Profile::from_code_points(9, 16, 0, true).is_none());
        assert!(Profile::from_code_points(9, 18, 0, true).is_none());
        assert!(Profile::from_code_points(1, 13, 1, true).is_none());
        assert!(Profile::from_code_points(200, 13, 0, true).is_none());
        // numbers that make no colours: a y of 0, primaries in a line, a gamma of nothing
        let w = [0.3127, 0.3290];
        assert!(Profile::from_primaries([0.3, 0.0], [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06]], Transfer::Srgb, false).is_none());
        assert!(Profile::from_primaries(w, [[0.1, 0.1], [0.2, 0.2], [0.3, 0.3]], Transfer::Srgb, false).is_none());
        assert!(Profile::from_primaries(w, [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06]], Transfer::Gamma(f32::NAN), false).is_none());
        assert!(Profile::from_primaries(w, [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06]], Transfer::Gamma(0.0), false).is_none());
    }

    #[test]
    #[ignore]
    fn speed() {
        // cargo test --release -p phai-image --lib icc::tests::speed -- --ignored --nocapture
        let d = |n: &str| std::fs::read(format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut px: Vec<u8> = (0..4000 * 3000 * 4).map(|i| ((i * 2654435761usize) >> 13) as u8).collect();
        for name in ["icc_p3_para.png", "icc_lut16_lab.png", "icc_cmyk_lut8.tif"] {
            let p = Profile::read(&crate::info(&d(name)).icc.unwrap()).unwrap();
            let now = std::time::Instant::now();
            let t = Transform::new(&p);
            let made = now.elapsed();
            if p.space == Space::Cmyk {
                for q in px.as_chunks_mut::<4>().0 {
                    let c = t.cmyk([q[0], q[1], q[2], q[3]]).unwrap();
                    q[..3].copy_from_slice(&c);
                }
            } else {
                t.apply(&mut px);
            }
            println!("{name}: made in {made:?}, 12 million pixels in {:?}", now.elapsed() - made);
        }
    }
}
