//! From the camera's colours to sRGB (DNG 1.7.1.0 chapter 6 and the camera profile's tags): the
//! white balance as shot, the colour matrices (one, two or three calibrations), the forward
//! matrices, the hue/saturation/value map, the baseline exposure, ProfileGainTableMap (1 and 2),
//! the look table and the tone curve, in linear ProPhoto RGB (RIMM) as the chapter says; then
//! linear sRGB under D50 by Bradford's adaptation, clipped, and the sRGB curve.
//!
//! Phai's choices where the specification leaves one: two calibrations are weighed by the
//! inverse of their colour temperatures as chapter 6 says, the white's temperature found by
//! McCamy's formula; with three, the third (made for the light as shot, chapter 6) is used, as the
//! picture is shown as shot; a tone curve keeps each colour's hue (its largest and smallest
//! channels through the curve, the middle one between them in the same proportion); a profile
//! without a tone curve is shown without one.

use super::ifd::Tags;
use crate::Error;

type M3 = [[f64; 3]; 3];

/// A matrix of `rows` × `cols`, row by row.
#[derive(Clone, Debug, PartialEq)]
struct Mat {
    rows: usize,
    cols: usize,
    v: Vec<f64>,
}

impl Mat {
    fn new(rows: usize, cols: usize, v: Vec<f64>) -> Option<Mat> {
        (v.len() == rows * cols && rows > 0 && cols > 0).then_some(Mat { rows, cols, v })
    }
    fn identity(n: usize) -> Mat {
        let mut v = vec![0.0; n * n];
        for i in 0..n {
            v[i * n + i] = 1.0;
        }
        Mat {
            rows: n,
            cols: n,
            v,
        }
    }
    fn diag(d: &[f64]) -> Mat {
        let n = d.len();
        let mut m = Mat::identity(n);
        for i in 0..n {
            m.v[i * n + i] = d[i];
        }
        m
    }
    fn at(&self, r: usize, c: usize) -> f64 {
        self.v[r * self.cols + c]
    }
    fn mul(&self, o: &Mat) -> Option<Mat> {
        if self.cols != o.rows {
            return None;
        }
        let mut v = vec![0.0; self.rows * o.cols];
        for r in 0..self.rows {
            for c in 0..o.cols {
                v[r * o.cols + c] = (0..self.cols).map(|k| self.at(r, k) * o.at(k, c)).sum();
            }
        }
        Some(Mat {
            rows: self.rows,
            cols: o.cols,
            v,
        })
    }
    fn apply(&self, x: &[f64]) -> Vec<f64> {
        (0..self.rows)
            .map(|r| {
                (0..self.cols)
                    .map(|c| self.at(r, c) * x.get(c).copied().unwrap_or(0.0))
                    .sum()
            })
            .collect()
    }
    fn transpose(&self) -> Mat {
        let mut v = vec![0.0; self.v.len()];
        for r in 0..self.rows {
            for c in 0..self.cols {
                v[c * self.rows + r] = self.at(r, c);
            }
        }
        Mat {
            rows: self.cols,
            cols: self.rows,
            v,
        }
    }
    /// The inverse of a square matrix (Gauss-Jordan with the largest pivot), None when singular.
    fn inverse(&self) -> Option<Mat> {
        let n = self.rows;
        if n != self.cols {
            return None;
        }
        let mut a = self.v.clone();
        let mut b = Mat::identity(n).v;
        for col in 0..n {
            let p =
                (col..n).max_by(|&i, &j| a[i * n + col].abs().total_cmp(&a[j * n + col].abs()))?;
            if a[p * n + col].abs() < 1e-12 {
                return None;
            }
            for k in 0..n {
                a.swap(col * n + k, p * n + k);
                b.swap(col * n + k, p * n + k);
            }
            let d = a[col * n + col];
            for k in 0..n {
                a[col * n + k] /= d;
                b[col * n + k] /= d;
            }
            for r in 0..n {
                if r != col {
                    let f = a[r * n + col];
                    for k in 0..n {
                        a[r * n + k] -= f * a[col * n + k];
                        b[r * n + k] -= f * b[col * n + k];
                    }
                }
            }
        }
        Some(Mat {
            rows: n,
            cols: n,
            v: b,
        })
    }
    /// The inverse, or for a matrix that is not square the pseudo-inverse (chapter 6).
    fn pseudo_inverse(&self) -> Option<Mat> {
        if self.rows == self.cols {
            return self.inverse();
        }
        let t = self.transpose();
        t.mul(self)?.inverse()?.mul(&t)
    }
    fn blend(a: &Mat, b: &Mat, wa: f64) -> Mat {
        Mat {
            rows: a.rows,
            cols: a.cols,
            v: a.v
                .iter()
                .zip(&b.v)
                .map(|(x, y)| x * wa + y * (1.0 - wa))
                .collect(),
        }
    }
    fn m3(&self) -> M3 {
        let mut m = [[0.0; 3]; 3];
        for (r, row) in m.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = self.at(r, c);
            }
        }
        m
    }
    fn from3(m: M3) -> Mat {
        Mat {
            rows: 3,
            cols: 3,
            v: m.iter().flatten().copied().collect(),
        }
    }
}

/// D50, the profile connection space's white (ICC.1 and DNG chapter 6).
const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

fn xy_to_xyz(x: f64, y: f64) -> [f64; 3] {
    let y = y.max(1e-6);
    [x / y, 1.0, (1.0 - x - y) / y]
}

fn xyz_to_xy(v: &[f64]) -> (f64, f64) {
    let s = v[0] + v[1] + v[2];
    if s.abs() < 1e-12 {
        (0.3457, 0.3585)
    } else {
        (v[0] / s, v[1] / s)
    }
}

/// Bradford's adaptation from white `from` to white `to` (XYZ).
fn bradford(from: [f64; 3], to: [f64; 3]) -> Mat {
    let b = Mat::from3([
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ]);
    let s = b.apply(&from);
    let d = b.apply(&to);
    let scale = Mat::diag(&[d[0] / s[0], d[1] / s[1], d[2] / s[2]]);
    b.inverse()
        .and_then(|bi| bi.mul(&scale)?.mul(&b))
        .unwrap_or(Mat::identity(3))
}

/// The RGB → XYZ matrix of a space with these primaries and white (xy).
fn rgb_to_xyz(prims: [[f64; 2]; 3], white: [f64; 2]) -> Mat {
    let cols: Vec<[f64; 3]> = prims.iter().map(|p| xy_to_xyz(p[0], p[1])).collect();
    let m = Mat::from3([
        [cols[0][0], cols[1][0], cols[2][0]],
        [cols[0][1], cols[1][1], cols[2][1]],
        [cols[0][2], cols[1][2], cols[2][2]],
    ]);
    let s = m
        .inverse()
        .map(|i| i.apply(&xy_to_xyz(white[0], white[1])))
        .unwrap_or(vec![1.0; 3]);
    m.mul(&Mat::diag(&s)).unwrap_or(Mat::identity(3))
}

/// ProPhoto RGB (ROMM, ISO 22028-2): its primaries and D50.
fn prophoto_to_xyz() -> Mat {
    rgb_to_xyz(
        [[0.7347, 0.2653], [0.1596, 0.8404], [0.0366, 0.0001]],
        [0.3457, 0.3585],
    )
}

/// sRGB (IEC 61966-2-1) seen from D50: XYZ (D50) → sRGB's linear RGB.
fn xyz_d50_to_srgb() -> Mat {
    let srgb = rgb_to_xyz([[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]], [0.3127, 0.3290]);
    let d65 = xy_to_xyz(0.3127, 0.3290);
    srgb.inverse()
        .and_then(|i| i.mul(&bradford(D50, d65)))
        .unwrap_or(Mat::identity(3))
}

/// The correlated colour temperature of a white (McCamy 1992, for 2000 to 12500 K).
fn temperature(x: f64, y: f64) -> f64 {
    let n = (x - 0.3320) / (0.1858 - y);
    (449.0 * n * n * n + 3525.0 * n * n + 6823.3 * n + 5520.33).clamp(1000.0, 50000.0)
}

/// An illuminant's temperature, from EXIF's LightSource codes (CIPA DC-008) or, for 255, the
/// IlluminantData tag's x-y chromaticity.
fn illuminant(code: u64, data: &[u8], big: bool) -> Option<f64> {
    Some(match code {
        17 => 2856.0,
        3 => 2850.0,
        24 => 3200.0,
        16 => 2940.0,
        15 => 3450.0,
        2 | 14 => 4150.0,
        18 => 4874.0,
        13 => 5050.0,
        23 => 5003.0,
        1 | 4 | 9 => 5500.0,
        20 => 5503.0,
        12 => 6430.0,
        10 => 6500.0,
        21 => 6504.0,
        19 => 6774.0,
        11 => 7500.0,
        22 => 7504.0,
        255 => {
            // DataType 0: x and y as RATIONAL (a spectral power distribution, 1, is not read)
            let u16_ = |a: usize| {
                data.get(a..a + 2).map(|s| {
                    if big {
                        u16::from_be_bytes([s[0], s[1]])
                    } else {
                        u16::from_le_bytes([s[0], s[1]])
                    }
                })
            };
            let u32_ = |a: usize| {
                data.get(a..a + 4).map(|s| {
                    if big {
                        u32::from_be_bytes([s[0], s[1], s[2], s[3]])
                    } else {
                        u32::from_le_bytes([s[0], s[1], s[2], s[3]])
                    }
                })
            };
            if u16_(0)? != 0 {
                return None;
            }
            let r = |a: usize| -> Option<f64> {
                let d = u32_(a + 4)? as f64;
                (d > 0.0).then(|| u32_(a).map(|n| n as f64 / d)).flatten()
            };
            let (x, y) = (r(2)?, r(10)?);
            if !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) || y <= 0.0 {
                return None;
            }
            temperature(x, y)
        }
        _ => return None,
    })
}

/// A hue/saturation/value table (ProfileHueSatMap, ProfileLookTable): hue, saturation and value
/// divisions, each entry a hue shift in degrees, a saturation scale and a value scale.
#[derive(Clone)]
struct HsvMap {
    hues: usize,
    sats: usize,
    vals: usize,
    data: Vec<f32>,
    srgb: bool,
}

impl HsvMap {
    fn read(t: &Tags, dims: u16, data: u16, encoding: u16) -> Option<HsvMap> {
        let d = t.uints(dims);
        let (hues, sats, vals) = (
            *d.first()? as usize,
            *d.get(1)? as usize,
            *d.get(2)? as usize,
        );
        if hues == 0
            || sats < 2
            || vals == 0
            || hues.checked_mul(sats)?.checked_mul(vals)? > 1 << 20
        {
            return None;
        }
        let v: Vec<f32> = t.reals(data).into_iter().map(|x| x as f32).collect();
        (v.len() == hues * sats * vals * 3).then_some(HsvMap {
            hues,
            sats,
            vals,
            data: v,
            srgb: t.uint(encoding, 0) == 1,
        })
    }

    fn blend(a: &HsvMap, b: &HsvMap, wa: f32) -> HsvMap {
        let mut m = a.clone();
        if a.data.len() == b.data.len() {
            m.data = a
                .data
                .iter()
                .zip(&b.data)
                .map(|(x, y)| x * wa + y * (1.0 - wa))
                .collect();
        }
        m
    }

    /// The table applied to one colour (chapter 6, "Applying the Hue/Saturation/Value Mapping
    /// Table"); `hdr` for a High Dynamic Range profile.
    fn apply(&self, rgb: [f32; 3], hdr: bool) -> [f32; 3] {
        let encode = hdr && self.vals > 1;
        let rgb = if encode { rgb.map(hdr_encode) } else { rgb };
        let (mut h, mut s, mut v) = hsv(rgb);
        let mut vi = if self.srgb && self.vals > 1 {
            srgb_encode(v)
        } else {
            v
        };
        if hdr {
            vi = vi.clamp(0.0, 1.0);
        }
        // the table's place: hue wraps, saturation and value from 0 to 1
        let fh = h / 6.0 * self.hues as f32;
        let fs = s.clamp(0.0, 1.0) * (self.sats - 1) as f32;
        let fv = vi.clamp(0.0, 1.0) * (self.vals - 1) as f32;
        let (h0, s0, v0) = (
            fh.floor(),
            fs.floor().min((self.sats - 2) as f32),
            fv.floor().min(self.vals.saturating_sub(2) as f32),
        );
        let (th, ts, tv) = (fh - h0, fs - s0, if self.vals > 1 { fv - v0 } else { 0.0 });
        let (h0, s0, v0) = (h0 as usize % self.hues, s0 as usize, v0 as usize);
        let h1 = (h0 + 1) % self.hues;
        let v1 = (v0 + 1).min(self.vals - 1);
        let e = |vv: usize, hh: usize, ss: usize, k: usize| {
            self.data[((vv * self.hues + hh) * self.sats + ss) * 3 + k]
        };
        let mut out = [0f32; 3];
        for (k, o) in out.iter_mut().enumerate() {
            let at_v = |vv: usize| {
                let a = e(vv, h0, s0, k) * (1.0 - ts) + e(vv, h0, s0 + 1, k) * ts;
                let b = e(vv, h1, s0, k) * (1.0 - ts) + e(vv, h1, s0 + 1, k) * ts;
                a * (1.0 - th) + b * th
            };
            *o = at_v(v0) * (1.0 - tv) + at_v(v1) * tv;
        }
        h = (h + out[0] / 60.0).rem_euclid(6.0);
        s = (s * out[1]).min(1.0);
        if self.srgb && self.vals > 1 {
            v = srgb_decode(srgb_encode(v) * out[2]);
        } else {
            v *= out[2];
        }
        if !hdr {
            v = v.min(1.0);
        }
        let rgb = from_hsv(h, s, v);
        if encode {
            rgb.map(hdr_decode)
        } else {
            rgb
        }
    }
}

/// RGB to hue (0 to 6), saturation and value.
fn hsv(c: [f32; 3]) -> (f32, f32, f32) {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let d = max - min;
    if max <= 0.0 || d <= 0.0 {
        return (0.0, 0.0, max.max(0.0));
    }
    let h = if max == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if max == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    (h, d / max, max)
}

fn from_hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn srgb_encode(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_decode(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// ProfileDynamicRange's encoding of [0, 16] into [0, 1], and its inverse.
fn hdr_encode(x: f32) -> f32 {
    let x = x.max(0.0);
    x * (256.0 + x) / (256.0 * (1.0 + x))
}

fn hdr_decode(f: f32) -> f32 {
    16.0 * (8.0 * f - 8.0 + (64.0 * f * f - 127.0 * f + 64.0).max(0.0).sqrt())
}

/// ProfileGainTableMap (1, or 2 with its gamma), in ProPhoto RGB after the exposure.
struct GainTable {
    grid: super::opcode::Grid,
    n: usize,
    weights: [f32; 5],
    gamma: f32,
    gains: Vec<f32>,
}

impl GainTable {
    /// The tag's bytes in either byte order: the one whose sizes add up to the tag's length.
    fn read(b: &[u8], two: bool) -> Option<GainTable> {
        for big in [true, false] {
            let u32_ = |a: usize| {
                b.get(a..a + 4).map(|s| {
                    if big {
                        u32::from_be_bytes([s[0], s[1], s[2], s[3]])
                    } else {
                        u32::from_le_bytes([s[0], s[1], s[2], s[3]])
                    }
                })
            };
            let f64_ = |a: usize| {
                b.get(a..a + 8).map(|s| {
                    let a: [u8; 8] = s.try_into().unwrap_or([0; 8]);
                    let v = if big {
                        f64::from_be_bytes(a)
                    } else {
                        f64::from_le_bytes(a)
                    };
                    if v.is_finite() {
                        v
                    } else {
                        0.0
                    }
                })
            };
            let f32_ = |a: usize| {
                u32_(a)
                    .map(f32::from_bits)
                    .map(|v| if v.is_finite() { v } else { 0.0 })
            };
            let (Some(pv), Some(ph), Some(n)) = (u32_(0), u32_(4), u32_(40)) else {
                continue;
            };
            let (pv, ph, n) = (pv as usize, ph as usize, n as usize);
            let (head, kind) = if two { (80, u32_(64)?) } else { (64, 3) };
            let size = match kind {
                0 => 1,
                1 | 2 => 2,
                3 => 4,
                _ => continue,
            };
            let Some(count) = pv.checked_mul(ph).and_then(|c| c.checked_mul(n)) else {
                continue;
            };
            if pv == 0
                || ph == 0
                || n == 0
                || count > 1 << 24
                || count.checked_mul(size).and_then(|c| c.checked_add(head)) != Some(b.len())
            {
                continue;
            }
            let grid = super::opcode::Grid {
                points_v: pv,
                points_h: ph,
                spacing_v: f64_(8)?,
                spacing_h: f64_(16)?,
                origin_v: f64_(24)?,
                origin_h: f64_(32)?,
            };
            let mut weights = [0f32; 5];
            for (i, w) in weights.iter_mut().enumerate() {
                *w = f32_(44 + 4 * i)?;
            }
            let (gamma, lo, hi) = if two {
                (f32_(68)?.clamp(0.25, 4.0), f32_(72)?, f32_(76)?)
            } else {
                (1.0, 0.0, 1.0)
            };
            let gains = (0..count)
                .map(|i| {
                    let a = head + i * size;
                    match kind {
                        0 => lo + b[a] as f32 / 255.0 * (hi - lo),
                        1 => {
                            lo + (if big {
                                u16::from_be_bytes([b[a], b[a + 1]])
                            } else {
                                u16::from_le_bytes([b[a], b[a + 1]])
                            }) as f32
                                / 65535.0
                                * (hi - lo)
                        }
                        2 => super::raw::half(if big {
                            u16::from_be_bytes([b[a], b[a + 1]])
                        } else {
                            u16::from_le_bytes([b[a], b[a + 1]])
                        }),
                        _ => f32_(a).unwrap_or(1.0),
                    }
                    .max(0.0)
                })
                .collect();
            return Some(GainTable {
                grid,
                n,
                weights,
                gamma,
                gains,
            });
        }
        None
    }
}

/// Everything needed to turn a demosaiced camera picture into sRGB.
pub(super) struct Render {
    n: usize,
    /// Camera (n planes, 0 to 1) → linear ProPhoto RGB, white balanced.
    to_pp: Mat,
    hue_sat: Option<HsvMap>,
    look: Option<HsvMap>,
    exposure: f32,
    gain_table: Option<GainTable>,
    tone: Option<Vec<f32>>,
    hdr: bool,
    pp_to_srgb: M3,
}

/// The camera profile and white balance of IFD 0, for a raw picture of `n` planes. The raw IFD
/// `raw` may hold ProfileGainTableMap.
pub(super) fn render(t: &Tags, raw: &Tags, n: usize) -> Result<Render, Error> {
    let pp = prophoto_to_xyz();
    let xyz_to_pp = pp.inverse().ok_or(Error::Bad("ProPhoto"))?;
    let pp_to_srgb = xyz_d50_to_srgb().mul(&pp).ok_or(Error::Bad("sRGB"))?.m3();
    let exposure = 2f32.powf((t.real(50730, 0.0) + t.real(51109, 0.0)).clamp(-10.0, 10.0) as f32);
    let hdr = {
        let b = t.bytes(52551);
        b.len() >= 4
            && (u16::from_be_bytes([b[0], b[1]]) == 1 && u16::from_be_bytes([b[2], b[3]]) == 1
                || u16::from_le_bytes([b[0], b[1]]) == 1 && u16::from_le_bytes([b[2], b[3]]) == 1)
    };
    let tone = tone_curve(&t.reals(50940), hdr);
    let gain_table =
        GainTable::read(t.bytes(52544), true).or_else(|| GainTable::read(raw.bytes(52525), false));
    let look = HsvMap::read(t, 50981, 50982, 51108);
    if n == 1 {
        // monochrome: the value is the luminance
        let to_pp = xyz_to_pp
            .mul(&Mat::new(3, 1, D50.to_vec()).ok_or(Error::Bad("grey"))?)
            .ok_or(Error::Bad("grey"))?;
        return Ok(Render {
            n,
            to_pp,
            hue_sat: None,
            look,
            exposure,
            gain_table,
            tone,
            hdr,
            pp_to_srgb,
        });
    }
    let read = |tag: u16, rows: usize, cols: usize| Mat::new(rows, cols, t.reals(tag));
    let cm: Vec<Option<Mat>> = [50721, 50722, 52531]
        .iter()
        .map(|&g| read(g, n, 3))
        .collect();
    let cm1 = cm[0]
        .clone()
        .ok_or(Error::Bad("DNG without ColorMatrix1"))?;
    // camera calibration only when the profile was made for the same reference camera
    let same_camera = t.bytes(50931) == t.bytes(50932);
    let cc: Vec<Mat> = [50723, 50724, 52530]
        .iter()
        .map(|&g| {
            if same_camera {
                read(g, n, n).unwrap_or(Mat::identity(n))
            } else {
                Mat::identity(n)
            }
        })
        .collect();
    let fm: Vec<Option<Mat>> = [50964, 50965, 52532]
        .iter()
        .map(|&g| read(g, 3, n))
        .collect();
    let rm: Vec<Option<Mat>> = [50725, 50726, 52538]
        .iter()
        .map(|&g| read(g, 3, n))
        .collect();
    let ab = {
        let v = t.reals(50727);
        Mat::diag(&if v.len() == n && v.iter().all(|&x| x > 0.0) {
            v
        } else {
            vec![1.0; n]
        })
    };
    let temps: Vec<Option<f64>> = [(50778, 52533), (50779, 52534), (52529, 52535)]
        .iter()
        .map(|&(code, data)| illuminant(t.uint(code, 0), t.bytes(data), t.r.big))
        .collect();
    // which calibration, or how much of the first: by the white's temperature
    let three = cm[2].is_some();
    let weight = |xy: (f64, f64)| -> f64 {
        if three || cm[1].is_none() {
            return 1.0;
        }
        let (Some(t1), Some(t2)) = (temps[0], temps[1]) else {
            return 1.0;
        };
        if (t1 - t2).abs() < 1.0 {
            return 1.0;
        }
        let tw = temperature(xy.0, xy.1);
        let (lo, hi) = if t1 < t2 { (t1, t2) } else { (t2, t1) };
        if tw <= lo {
            return if t1 < t2 { 1.0 } else { 0.0 };
        }
        if tw >= hi {
            return if t1 > t2 { 1.0 } else { 0.0 };
        }
        (1.0 / tw - 1.0 / t2) / (1.0 / t1 - 1.0 / t2)
    };
    let pick = |set: &[Option<Mat>], w: f64| -> Option<Mat> {
        if three {
            return set[2].clone();
        }
        match (&set[0], &set[1]) {
            (Some(a), Some(b)) => Some(Mat::blend(a, b, w)),
            (Some(a), None) => Some(a.clone()),
            _ => None,
        }
    };
    let pick_cc = |w: f64| {
        if three {
            cc[2].clone()
        } else {
            Mat::blend(&cc[0], &cc[1], w)
        }
    };
    let xyz_to_camera = |w: f64| -> Option<Mat> {
        ab.mul(&pick_cc(w))?
            .mul(&pick(&cm, w).unwrap_or(cm1.clone()))
    };
    // the white as shot: AsShotNeutral, or AsShotWhiteXY, or D50
    let neutral_tag = t.reals(50728);
    let (xy, neutral) = if neutral_tag.len() == n && neutral_tag.iter().all(|&v| v > 0.0) {
        // chapter 6: the white's xy found by turns, each guess giving the next calibration weight
        let mut xy = (0.3457, 0.3585);
        for _ in 0..30 {
            let m = xyz_to_camera(weight(xy))
                .and_then(|m| m.pseudo_inverse())
                .ok_or(Error::Bad("DNG colour matrix"))?;
            let next = xyz_to_xy(&m.apply(&neutral_tag));
            let done = (next.0 - xy.0).abs() + (next.1 - xy.1).abs() < 1e-7;
            xy = next;
            if done {
                break;
            }
        }
        (xy, neutral_tag)
    } else {
        let v = t.reals(50729);
        let xy = if v.len() == 2 && v[1] > 0.0 {
            (v[0], v[1])
        } else {
            (0.3457, 0.3585)
        };
        let m = xyz_to_camera(weight(xy)).ok_or(Error::Bad("DNG colour matrix"))?;
        (xy, m.apply(&xy_to_xyz(xy.0, xy.1)))
    };
    // the camera's neutral at most 1: a pixel of that colour is the white, D50 with Y = 1
    let peak = neutral.iter().copied().fold(0.0f64, f64::max);
    if peak <= 0.0 {
        return Err(Error::Bad("DNG white balance"));
    }
    let neutral: Vec<f64> = neutral.iter().map(|v| v / peak).collect();
    let w = weight(xy);
    let abcc_inv = ab
        .mul(&pick_cc(w))
        .and_then(|m| m.inverse())
        .ok_or(Error::Bad("DNG calibration"))?;
    let camera_to_xyz = if let Some(f) = pick(&fm, w) {
        let reference = abcc_inv.apply(&neutral);
        if reference.iter().any(|&v| v <= 0.0) {
            return Err(Error::Bad("DNG white balance"));
        }
        let d = Mat::diag(&reference.iter().map(|v| 1.0 / v).collect::<Vec<_>>());
        f.mul(&d)
            .and_then(|m| m.mul(&abcc_inv))
            .ok_or(Error::Bad("DNG forward matrix"))?
    } else {
        let to_cam = xyz_to_camera(w).ok_or(Error::Bad("DNG colour matrix"))?;
        let inv = match (n, pick(&rm, w)) {
            (3, _) => to_cam.inverse(),
            (_, Some(r)) => r
                .mul(&to_cam)
                .and_then(|m| m.inverse())
                .and_then(|m| m.mul(&r)),
            _ => to_cam.pseudo_inverse(),
        }
        .ok_or(Error::Bad("DNG colour matrix"))?;
        let m = bradford(xy_to_xyz(xy.0, xy.1), D50)
            .mul(&inv)
            .ok_or(Error::Bad("DNG colour matrix"))?;
        let y = m.apply(&neutral)[1];
        if y <= 0.0 {
            return Err(Error::Bad("DNG white balance"));
        }
        Mat {
            rows: m.rows,
            cols: m.cols,
            v: m.v.iter().map(|v| v / y).collect(),
        }
    };
    let to_pp = xyz_to_pp
        .mul(&camera_to_xyz)
        .ok_or(Error::Bad("DNG colour matrix"))?;
    let maps: Vec<Option<HsvMap>> = [50938, 50939, 52537]
        .iter()
        .map(|&g| HsvMap::read(t, 50937, g, 51107))
        .collect();
    let hue_sat = if three {
        maps[2].clone()
    } else {
        match (&maps[0], &maps[1]) {
            (Some(a), Some(b)) => Some(HsvMap::blend(a, b, w as f32)),
            (Some(a), None) => Some(a.clone()),
            _ => None,
        }
    };
    Ok(Render {
        n,
        to_pp,
        hue_sat,
        look,
        exposure,
        gain_table,
        tone,
        hdr,
        pp_to_srgb,
    })
}

/// ProfileToneCurve as a table of 4097 steps over [0, 1] (a natural cubic spline through its
/// points, as the tag says), None when it is not a whole curve.
fn tone_curve(v: &[f64], hdr: bool) -> Option<Vec<f32>> {
    if v.len() < 4 || !v.len().is_multiple_of(2) || v.len() > 2 * 8192 {
        return None;
    }
    let x: Vec<f64> = v.iter().step_by(2).copied().collect();
    let y: Vec<f64> = v.iter().skip(1).step_by(2).copied().collect();
    if x.windows(2).any(|p| p[1] <= p[0]) || x[0] < 0.0 || (!hdr && x[x.len() - 1] > 1.0) {
        return None;
    }
    let n = x.len();
    // second derivatives of a natural spline (zero at both ends)
    let mut m = vec![0.0; n];
    if n > 2 {
        let mut a = vec![0.0; n];
        let mut b = vec![0.0; n];
        let mut c = vec![0.0; n];
        let mut d = vec![0.0; n];
        for i in 1..n - 1 {
            let (h0, h1) = (x[i] - x[i - 1], x[i + 1] - x[i]);
            a[i] = h0;
            b[i] = 2.0 * (h0 + h1);
            c[i] = h1;
            d[i] = 6.0 * ((y[i + 1] - y[i]) / h1 - (y[i] - y[i - 1]) / h0);
        }
        for i in 2..n - 1 {
            let f = a[i] / b[i - 1];
            b[i] -= f * c[i - 1];
            d[i] -= f * d[i - 1];
        }
        for i in (1..n - 1).rev() {
            m[i] = (d[i] - if i + 1 < n - 1 { c[i] * m[i + 1] } else { 0.0 }) / b[i];
        }
    }
    let at = |t: f64| -> f64 {
        if t <= x[0] {
            return y[0];
        }
        let i = x.partition_point(|&v| v <= t).clamp(1, n - 1);
        let (x0, x1) = (x[i - 1], x[i]);
        if t >= x[n - 1] {
            return y[n - 1];
        }
        let h = x1 - x0;
        let (a, b) = ((x1 - t) / h, (t - x0) / h);
        a * y[i - 1]
            + b * y[i]
            + ((a * a * a - a) * m[i - 1] + (b * b * b - b) * m[i]) * h * h / 6.0
    };
    Some(
        (0..=4096)
            .map(|i| at(i as f64 / 4096.0).clamp(0.0, 1.0) as f32)
            .collect(),
    )
}

fn curve(t: &[f32], v: f32) -> f32 {
    if v <= 0.0 {
        return t[0];
    }
    if v >= 1.0 {
        // past the last point: the line through it at its slope
        let slope = (t[4096] - t[4095]) * 4096.0;
        return t[4096] + (v - 1.0) * slope;
    }
    let f = v * 4096.0;
    let i = (f as usize).min(4095);
    let k = f - i as f32;
    t[i] * (1.0 - k) + t[i + 1] * k
}

/// The tone curve on one colour, its hue kept: the largest and smallest channels through the
/// curve, the middle one where it was between them.
fn tone(t: &[f32], c: [f32; 3], hdr: bool) -> [f32; 3] {
    let enc = |v: f32| {
        if hdr {
            hdr_encode(v)
        } else {
            v.clamp(0.0, 1.0)
        }
    };
    let dec = |v: f32| {
        if hdr {
            hdr_decode(v)
        } else {
            v.clamp(0.0, 1.0)
        }
    };
    let c = c.map(enc);
    let mut i = [0usize, 1, 2];
    i.sort_by(|&a, &b| c[a].total_cmp(&c[b]));
    let (lo, mid, hi) = (c[i[0]], c[i[1]], c[i[2]]);
    let (lo2, hi2) = (curve(t, lo), curve(t, hi));
    let mid2 = if hi > lo {
        lo2 + (hi2 - lo2) * (mid - lo) / (hi - lo)
    } else {
        lo2
    };
    let mut out = [0f32; 3];
    out[i[0]] = dec(lo2);
    out[i[1]] = dec(mid2);
    out[i[2]] = dec(hi2);
    out
}

impl Render {
    /// The picture `img` (the render's planes, 0 to 65535) to sRGB, RGBA. `origin` and `whole`
    /// place it in the area ProfileGainTableMap covers (the active area, after the warps).
    pub(super) fn to_srgb(
        &self,
        img: &super::Planes,
        origin: (usize, usize),
        whole: (usize, usize),
    ) -> Vec<u8> {
        let n = self.n;
        let m: Vec<f32> = self.to_pp.v.iter().map(|&v| v as f32).collect();
        let s = self.pp_to_srgb.map(|r| r.map(|v| v as f32));
        // linear to sRGB's 8 bits through a table of 4096 steps (a formula below the second step)
        let enc: Vec<u8> = (0..=4096)
            .map(|i| (srgb_encode(i as f32 / 4096.0) * 255.0).round() as u8)
            .collect();
        let to8 = |v: f32| -> u8 {
            if v <= 0.0 {
                0
            } else if v >= 1.0 {
                255
            } else if v < 2.0 / 4096.0 {
                (srgb_encode(v) * 255.0).round() as u8
            } else {
                enc[(v * 4096.0 + 0.5) as usize]
            }
        };
        let gt = self.gain_table.as_ref().map(|g| {
            let rows = super::opcode::Grid::along(
                whole.1,
                g.grid.points_v,
                g.grid.spacing_v,
                g.grid.origin_v,
            );
            let cols = super::opcode::Grid::along(
                whole.0,
                g.grid.points_h,
                g.grid.spacing_h,
                g.grid.origin_h,
            );
            (g, rows, cols)
        });
        let mut out = vec![0u8; img.w * img.h * 4];
        // each band of rows on a core of its own (crate::par): every pixel is its own
        crate::par::rows(&mut out, img.w * 4, |first, band| {
            let mut cam = [0f32; 4];
            for (r, line) in band.chunks_mut(img.w * 4).enumerate() {
                let y = first + r;
                for x in 0..img.w {
                    let i = (y * img.w + x) * n;
                    for k in 0..n {
                        cam[k] = img.v[i + k] as f32 / 65535.0;
                    }
                    let mut c = [0f32; 3];
                    for (r, v) in c.iter_mut().enumerate() {
                        *v = (0..n).map(|k| m[r * n + k] * cam[k]).sum();
                    }
                    if let Some(h) = &self.hue_sat {
                        c = h.apply(c.map(|v| v.max(0.0)), self.hdr);
                    }
                    c = c.map(|v| v * self.exposure);
                    if let Some((g, rows, cols)) = &gt {
                        let (r0, fr) = rows[(y + origin.1).min(rows.len() - 1)];
                        let (c0, fc) = cols[(x + origin.0).min(cols.len() - 1)];
                        let ins = [
                            c[0],
                            c[1],
                            c[2],
                            c[0].min(c[1]).min(c[2]),
                            c[0].max(c[1]).max(c[2]),
                        ];
                        let mut t: f32 = ins.iter().zip(&g.weights).map(|(a, b)| a * b).sum();
                        t = t.clamp(0.0, 1.0).powf(g.gamma);
                        let fi = (t * g.n as f32).clamp(0.0, (g.n - 1) as f32);
                        let k = (fi as usize).min(g.n.saturating_sub(2));
                        let kf = if g.n > 1 { fi - k as f32 } else { 0.0 };
                        let k1 = (k + 1).min(g.n - 1);
                        let table = |rr: usize, cc: usize| {
                            let rr = rr.min(g.grid.points_v - 1);
                            let cc = cc.min(g.grid.points_h - 1);
                            let base = (rr * g.grid.points_h + cc) * g.n;
                            g.gains[base + k] * (1.0 - kf) + g.gains[base + k1] * kf
                        };
                        let top = table(r0, c0) * (1.0 - fc) + table(r0, c0 + 1) * fc;
                        let bottom = table(r0 + 1, c0) * (1.0 - fc) + table(r0 + 1, c0 + 1) * fc;
                        let gain = top * (1.0 - fr) + bottom * fr;
                        c = c.map(|v| v * gain);
                    }
                    if let Some(l) = &self.look {
                        c = l.apply(c.map(|v| v.max(0.0)), self.hdr);
                    }
                    if let Some(t) = &self.tone {
                        c = tone(t, c, self.hdr);
                    }
                    let o = x * 4;
                    for r in 0..3 {
                        line[o + r] = to8(s[r][0] * c[0] + s[r][1] * c[1] + s[r][2] * c[2]);
                    }
                    line[o + 3] = 255;
                }
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trip_and_an_identity_map() {
        let map = HsvMap {
            hues: 6,
            sats: 2,
            vals: 1,
            data: [0.0, 1.0, 1.0].repeat(12),
            srgb: false,
        };
        for c in [
            [0.05f32, 0.3, 0.6],
            [0.6, 0.3, 0.05],
            [0.3, 0.6, 0.05],
            [0.2, 0.2, 0.2],
            [0.0, 0.0, 0.9],
            [0.9, 0.0, 0.5],
            [0.01, 0.4, 0.75],
        ] {
            let (h, s, v) = hsv(c);
            let back = from_hsv(h, s, v);
            let mapped = map.apply(c, false);
            for k in 0..3 {
                assert!((back[k] - c[k]).abs() < 1e-5, "{c:?} hsv {back:?}");
                assert!((mapped[k] - c[k]).abs() < 1e-5, "{c:?} map {mapped:?}");
            }
        }
    }
}

#[cfg(test)]
mod more {
    use super::*;

    #[test]
    fn the_tone_curve_goes_through_its_points() {
        let pts = [0.0, 0.0, 0.25, 0.15, 0.5, 0.5, 0.75, 0.85, 1.0, 1.0];
        let t = tone_curve(&pts, false).unwrap();
        for p in pts.chunks(2) {
            assert!((curve(&t, p[0] as f32) - p[1] as f32).abs() < 1e-3, "{p:?}");
        }
        assert!(t.windows(2).all(|w| w[1] >= w[0] - 1e-6), "rising");
        assert!(
            tone_curve(&[0.0, 0.0, 0.5, 0.5, 0.4, 0.6, 1.0, 1.0], false).is_none(),
            "x must rise"
        );
        // a colour's hue kept: the middle channel stays where it was between the others
        let c = tone(&t, [0.2, 0.5, 0.8], false);
        assert!(((c[1] - c[0]) / (c[2] - c[0]) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn hdr_encoding_and_back() {
        for x in [0.0f32, 0.1, 0.5, 1.0, 2.0, 8.0, 16.0] {
            assert!(
                (hdr_decode(hdr_encode(x)) - x).abs() < 1e-3 * (1.0 + x),
                "{x}"
            );
        }
        assert!((hdr_encode(16.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn white_temperatures() {
        // McCamy's formula near the illuminants' own temperatures
        assert!((temperature(0.3127, 0.3290) - 6504.0).abs() < 30.0);
        assert!((temperature(0.44757, 0.40745) - 2856.0).abs() < 30.0);
        assert!((temperature(0.3457, 0.3585) - 5003.0).abs() < 30.0);
        assert_eq!(illuminant(21, &[], false), Some(6504.0));
        assert_eq!(illuminant(0, &[], false), None);
        // 255 with x-y data (SHORT 0, then two RATIONALs)
        let mut d = 0u16.to_le_bytes().to_vec();
        for (n, k) in [(3127u32, 10000u32), (3290, 10000)] {
            d.extend_from_slice(&n.to_le_bytes());
            d.extend_from_slice(&k.to_le_bytes());
        }
        assert!((illuminant(255, &d, false).unwrap() - 6504.0).abs() < 30.0);
        assert_eq!(illuminant(255, &d[..6], false), None);
    }

    #[test]
    fn matrices() {
        let m = Mat::new(3, 3, vec![2.0, 1.0, 0.0, 0.0, 1.0, 3.0, 1.0, 0.0, 1.0]).unwrap();
        let i = m.inverse().unwrap();
        assert_eq!(
            m.mul(&i)
                .unwrap()
                .v
                .iter()
                .map(|v| (v * 1e9).round() / 1e9)
                .collect::<Vec<_>>(),
            Mat::identity(3).v
        );
        assert!(
            Mat::new(2, 2, vec![1.0, 2.0, 2.0, 4.0])
                .unwrap()
                .inverse()
                .is_none(),
            "singular"
        );
        // ProPhoto's white is D50; sRGB's white seen from D50 is (1, 1, 1)
        let w = prophoto_to_xyz().apply(&[1.0, 1.0, 1.0]);
        assert!((w[0] - D50[0]).abs() < 2e-3 && (w[2] - D50[2]).abs() < 2e-3);
        let s = xyz_d50_to_srgb().apply(&D50);
        assert!(s.iter().all(|v| (v - 1.0).abs() < 2e-3), "{s:?}");
    }
}
