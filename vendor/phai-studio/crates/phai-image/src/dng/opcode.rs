//! DNG opcode lists (DNG 1.7.1.0 chapter 7): each opcode in turn, its parameters big-endian
//! whatever the file's byte order. Read here: WarpRectilinear (1), WarpFisheye (2),
//! FixVignetteRadial (3), FixBadPixelsConstant (4), FixBadPixelsList (5), TrimBounds (6, after
//! demosaicing), MapTable (7), MapPolynomial (8), GainMap (9), DeltaPerRow/Column (10, 11),
//! ScalePerRow/Column (12, 13) and WarpRectilinear2 (14). An opcode not read here is skipped when
//! the file marks it optional; otherwise the list fails, and the picture is shown from the file's
//! preview instead.
//!
//! The samples are 16-bit (0 to 65535 standing for 0.0 to 1.0); each opcode's result is clipped to
//! that range, as the chapter's processing model says.

use super::Planes;
use crate::Error;

/// Parameters read big-endian, a short list giving an error rather than zeros.
struct P<'a> {
    b: &'a [u8],
    at: usize,
}

impl P<'_> {
    fn u32(&mut self) -> Result<u32, Error> {
        let s = self
            .b
            .get(self.at..self.at + 4)
            .ok_or(Error::Bad("DNG opcode parameters cut short"))?;
        self.at += 4;
        Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn f32(&mut self) -> Result<f64, Error> {
        let v = f32::from_bits(self.u32()?) as f64;
        Ok(if v.is_finite() { v } else { 0.0 })
    }
    fn f64(&mut self) -> Result<f64, Error> {
        let s = self
            .b
            .get(self.at..self.at + 8)
            .ok_or(Error::Bad("DNG opcode parameters cut short"))?;
        self.at += 8;
        let v = f64::from_be_bytes(s.try_into().unwrap_or([0; 8]));
        Ok(if v.is_finite() { v } else { 0.0 })
    }
    fn left(&self) -> usize {
        self.b.len().saturating_sub(self.at)
    }
}

/// When in the pipeline a list is applied: to the stored values (1), to the linear values before
/// demosaicing (2), or after it (3).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    One,
    Two,
    Three,
}

/// The newest DNG version whose opcodes this reads (DNG 1.7.1.0 chapter 7: a reader never applies
/// an opcode of a later version).
const NEWEST: u32 = 0x0107_0100;

/// Applies opcode list `list` to `img`. `phase` is the CFA's Bayer phase when the picture is
/// still a mosaic (for the bad-pixel opcodes).
pub(super) fn apply(list: &[u8], img: &mut Planes, stage: Stage) -> Result<(), Error> {
    if list.is_empty() {
        return Ok(());
    }
    let mut p = P { b: list, at: 0 };
    let count = p.u32()? as usize;
    if count > p.left() / 16 {
        return Err(Error::Bad("DNG opcode list longer than its data"));
    }
    let mut skip_warp = false;
    for _ in 0..count {
        let id = p.u32()?;
        let version = p.u32()?;
        let flags = p.u32()?;
        let size = p.u32()? as usize;
        let body =
            p.b.get(p.at..p.at + size)
                .ok_or(Error::Bad("DNG opcode cut short"))?;
        p.at += size;
        let optional = flags & 1 == 1;
        if skip_warp && matches!(id, 1 | 2) {
            skip_warp = false;
            continue;
        }
        skip_warp = false;
        let done = if version > NEWEST {
            Ok(false)
        } else {
            one(id, body, img, stage)
        };
        match done {
            Ok(true) => skip_warp = id == 14 && optional,
            Ok(false) | Err(_) if optional => {}
            Ok(false) => return Err(Error::Bad("DNG opcode not read here")),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// One opcode; false when it is not one read here (or not at this stage).
fn one(id: u32, body: &[u8], img: &mut Planes, stage: Stage) -> Result<bool, Error> {
    let mut p = P { b: body, at: 0 };
    match id {
        1 | 2 | 14 if stage == Stage::Three => warp(id, &mut p, img)?,
        3 if stage == Stage::Three => vignette(&mut p, img)?,
        4 | 5 if stage != Stage::Three => bad_pixels(id, &mut p, img)?,
        6 if stage == Stage::Three => trim(&mut p, img)?,
        7..=13 => area_op(id, &mut p, img)?,
        _ => return Ok(false),
    }
    Ok(true)
}

/// The area and planes an opcode of 7 to 13 changes: rows, columns (each every `pitch`), planes.
struct Area {
    rows: Vec<usize>,
    cols: Vec<usize>,
    planes: std::ops::Range<usize>,
}

fn area(p: &mut P, img: &Planes) -> Result<Area, Error> {
    let (top, left, bottom, right) = (
        p.u32()? as usize,
        p.u32()? as usize,
        p.u32()? as usize,
        p.u32()? as usize,
    );
    let (plane, planes) = (p.u32()? as usize, p.u32()? as usize);
    let (rp, cp) = (p.u32()?.max(1) as usize, p.u32()?.max(1) as usize);
    let rows = (top..bottom.min(img.h)).step_by(rp).collect();
    let cols = (left..right.min(img.w)).step_by(cp).collect();
    let planes = plane.min(img.n)..plane.saturating_add(planes).min(img.n);
    Ok(Area { rows, cols, planes })
}

fn clip(v: f64) -> u16 {
    (v * 65535.0).round().clamp(0.0, 65535.0) as u16
}

fn area_op(id: u32, p: &mut P, img: &mut Planes) -> Result<(), Error> {
    let a = area(p, img)?;
    let (w, n) = (img.w, img.n);
    let v = &mut img.v;
    match id {
        7 => {
            let size = p.u32()? as usize;
            if size == 0 || size > 65536 || size * 2 > p.left() {
                return Err(Error::Bad("DNG MapTable size"));
            }
            let table: Vec<u16> = (0..size)
                .map(|i| u16::from_be_bytes([p.b[p.at + 2 * i], p.b[p.at + 2 * i + 1]]))
                .collect();
            for &r in &a.rows {
                for &c in &a.cols {
                    for k in a.planes.clone() {
                        let i = (r * w + c) * n + k;
                        v[i] = table[(v[i] as usize).min(size - 1)];
                    }
                }
            }
        }
        8 => {
            let degree = p.u32()? as usize;
            if degree > 8 {
                return Err(Error::Bad("DNG MapPolynomial degree"));
            }
            let c: Vec<f64> = (0..=degree).map(|_| p.f64()).collect::<Result<_, _>>()?;
            // a table of all 65536 results: one evaluation each, whatever the picture's size
            let table: Vec<u16> = (0..65536u32)
                .map(|x| {
                    let x = x as f64 / 65535.0;
                    clip(c.iter().rev().fold(0.0, |s, k| s * x + k))
                })
                .collect();
            for &r in &a.rows {
                for &col in &a.cols {
                    for k in a.planes.clone() {
                        let i = (r * w + col) * n + k;
                        v[i] = table[v[i] as usize];
                    }
                }
            }
        }
        9 => gain_map(p, &a, img)?,
        10..=13 => {
            let count = p.u32()? as usize;
            let along_rows = matches!(id, 10 | 12);
            let want = if along_rows {
                a.rows.len()
            } else {
                a.cols.len()
            };
            if count != want || count * 4 > p.left() {
                return Err(Error::Bad("DNG per-row or per-column count"));
            }
            let k: Vec<f64> = (0..count).map(|_| p.f32()).collect::<Result<_, _>>()?;
            let add = id <= 11;
            for (ri, &r) in a.rows.iter().enumerate() {
                for (ci, &c) in a.cols.iter().enumerate() {
                    let f = k[if along_rows { ri } else { ci }];
                    for pl in a.planes.clone() {
                        let i = (r * w + c) * n + pl;
                        let x = v[i] as f64 / 65535.0;
                        v[i] = clip(if add { x + f } else { x * f });
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// A gain map's place over the picture (GainMap, ProfileGainTableMap): how many points, the
/// spacing and origin as parts of the picture's height and width.
pub(super) struct Grid {
    pub points_v: usize,
    pub points_h: usize,
    pub spacing_v: f64,
    pub spacing_h: f64,
    pub origin_v: f64,
    pub origin_h: f64,
}

impl Grid {
    /// For each of `len` pixels along one direction: the map's point before it and the weight of
    /// the one after (pixel centres, as ProfileGainTableMap's sampling conventions say; outside the
    /// map its edge is kept).
    pub fn along(len: usize, points: usize, spacing: f64, origin: f64) -> Vec<(usize, f32)> {
        (0..len)
            .map(|i| {
                if points <= 1 || spacing <= 0.0 {
                    return (0, 0.0);
                }
                let at = (((i as f64 + 0.5) / len as f64 - origin) / spacing)
                    .clamp(0.0, (points - 1) as f64);
                let k = (at.floor() as usize).min(points - 2);
                (k, (at - k as f64) as f32)
            })
            .collect()
    }
}

fn gain_map(p: &mut P, a: &Area, img: &mut Planes) -> Result<(), Error> {
    let g = Grid {
        points_v: p.u32()? as usize,
        points_h: p.u32()? as usize,
        spacing_v: p.f64()?,
        spacing_h: p.f64()?,
        origin_v: p.f64()?,
        origin_h: p.f64()?,
    };
    let map_planes = p.u32()? as usize;
    if g.points_v == 0
        || g.points_h == 0
        || map_planes == 0
        || g.points_v
            .checked_mul(g.points_h)
            .and_then(|n| n.checked_mul(map_planes))
            .is_none_or(|n| n * 4 > p.left())
    {
        return Err(Error::Bad("DNG GainMap size"));
    }
    let gains: Vec<f32> = (0..g.points_v * g.points_h * map_planes)
        .map(|_| p.f32().map(|v| v as f32))
        .collect::<Result<_, _>>()?;
    let rows = Grid::along(img.h, g.points_v, g.spacing_v, g.origin_v);
    let cols = Grid::along(img.w, g.points_h, g.spacing_h, g.origin_h);
    let (w, n) = (img.w, img.n);
    let at = |r: usize, c: usize, m: usize| {
        gains[(r.min(g.points_v - 1) * g.points_h + c.min(g.points_h - 1)) * map_planes + m]
    };
    for &r in &a.rows {
        let (r0, fr) = rows[r];
        for &c in &a.cols {
            let (c0, fc) = cols[c];
            for k in a.planes.clone() {
                let m = (k - a.planes.start).min(map_planes - 1);
                let top = at(r0, c0, m) * (1.0 - fc) + at(r0, c0 + 1, m) * fc;
                let bottom = at(r0 + 1, c0, m) * (1.0 - fc) + at(r0 + 1, c0 + 1, m) * fc;
                let gain = top * (1.0 - fr) + bottom * fr;
                let i = (r * w + c) * n + k;
                img.v[i] = (img.v[i] as f32 * gain).round().clamp(0.0, 65535.0) as u16;
            }
        }
    }
    Ok(())
}

/// The optical centre and the distance to the farthest pixel (chapter 7, the warps and
/// FixVignetteRadial).
fn centre(p: &mut P, img: &Planes) -> Result<(f64, f64, f64), Error> {
    let (ex, ey) = (p.f64()?, p.f64()?);
    let (x1, y1) = ((img.w - 1) as f64, (img.h - 1) as f64);
    let (cx, cy) = (ex * x1, ey * y1);
    let mx = cx.abs().max((x1 - cx).abs());
    let my = cy.abs().max((y1 - cy).abs());
    let m = (mx * mx + my * my).sqrt();
    Ok((cx, cy, if m > 0.0 { m } else { 1.0 }))
}

fn vignette(p: &mut P, img: &mut Planes) -> Result<(), Error> {
    let k: Vec<f64> = (0..5).map(|_| p.f64()).collect::<Result<_, _>>()?;
    let (cx, cy, m) = centre(p, img)?;
    let (w, n) = (img.w, img.n);
    for y in 0..img.h {
        for x in 0..w {
            let r2 = ((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)) / (m * m);
            let g = 1.0 + r2 * (k[0] + r2 * (k[1] + r2 * (k[2] + r2 * (k[3] + r2 * k[4]))));
            for c in 0..n {
                let i = (y * w + x) * n + c;
                img.v[i] = (img.v[i] as f64 * g).round().clamp(0.0, 65535.0) as u16;
            }
        }
    }
    Ok(())
}

/// One plane's warp coefficients: radial terms (as many as the opcode has), tangential terms,
/// and (WarpRectilinear2) the valid radius range and whether the radial term divides.
#[derive(Clone)]
struct Warp {
    radial: Vec<f64>,
    t0: f64,
    t1: f64,
    range: (f64, f64),
    divide: bool,
}

fn warp(id: u32, p: &mut P, img: &mut Planes) -> Result<(), Error> {
    let sets = p.u32()? as usize;
    if sets == 0 || (sets != 1 && sets != img.n) {
        return Err(Error::Bad("DNG warp's coefficient sets"));
    }
    let mut ks = Vec::with_capacity(sets);
    for _ in 0..sets {
        let radial: Vec<f64> = (0..match id {
            1 => 4,
            2 => 4,
            _ => 15,
        })
            .map(|_| p.f64())
            .collect::<Result<_, _>>()?;
        let (t0, t1) = if id == 2 {
            (0.0, 0.0)
        } else {
            (p.f64()?, p.f64()?)
        };
        let range = if id == 14 {
            (p.f64()?, p.f64()?)
        } else {
            (0.0, 1.0)
        };
        ks.push(Warp {
            radial,
            t0,
            t1,
            range,
            divide: false,
        });
    }
    let (cx, cy, m) = centre(p, img)?;
    if id == 14 {
        let divide = p.u32()? != 0;
        ks.iter_mut().for_each(|k| k.divide = divide);
    }
    let (w, h, n) = (img.w, img.h, img.n);
    let src = img.v.clone();
    // where pixel (x, y) of plane k comes from
    let from = |k: &Warp, x: usize, y: usize| -> (f64, f64) {
        let dx = (x as f64 - cx) / m;
        let dy = (y as f64 - cy) / m;
        let r2 = dx * dx + dy * dy;
        let r = r2.sqrt();
        let c = &k.radial;
        let f = match id {
            1 => c[0] + r2 * (c[1] + r2 * (c[2] + r2 * c[3])),
            2 => {
                if r < 1e-12 {
                    c[0]
                } else {
                    let t = r.atan();
                    let t2 = t * t;
                    t * (c[0] + t2 * (c[1] + t2 * (c[2] + t2 * c[3]))) / r
                }
            }
            _ => {
                let rc = r.clamp(k.range.0, k.range.1.max(k.range.0));
                let f = c.iter().rev().fold(0.0, |s, v| s * rc + v);
                if k.divide {
                    if f.abs() < 1e-12 {
                        1.0
                    } else {
                        1.0 / f
                    }
                } else {
                    f
                }
            }
        };
        let (mut ox, mut oy) = (f * dx, f * dy);
        if id != 2 {
            ox += k.t0 * 2.0 * dx * dy + k.t1 * (r2 + 2.0 * dx * dx);
            oy += k.t1 * 2.0 * dx * dy + k.t0 * (r2 + 2.0 * dy * dy);
        }
        (cx + m * ox, cy + m * oy)
    };
    let sample = |k: usize, sx: f64, sy: f64| -> u16 {
        let sx = sx.clamp(0.0, (w - 1) as f64);
        let sy = sy.clamp(0.0, (h - 1) as f64);
        let (x0, y0) = (sx.floor() as usize, sy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (sx - x0 as f64, sy - y0 as f64);
        let g = |x: usize, y: usize| src[(y * w + x) * n + k] as f64;
        let v = (g(x0, y0) * (1.0 - fx) + g(x1, y0) * fx) * (1.0 - fy)
            + (g(x0, y1) * (1.0 - fx) + g(x1, y1) * fx) * fy;
        v.round().clamp(0.0, 65535.0) as u16
    };
    for y in 0..h {
        for x in 0..w {
            if sets == 1 {
                let (sx, sy) = from(&ks[0], x, y);
                for k in 0..n {
                    img.v[(y * w + x) * n + k] = sample(k, sx, sy);
                }
            } else {
                for (k, set) in ks.iter().enumerate() {
                    let (sx, sy) = from(set, x, y);
                    img.v[(y * w + x) * n + k] = sample(k, sx, sy);
                }
            }
        }
    }
    Ok(())
}

fn trim(p: &mut P, img: &mut Planes) -> Result<(), Error> {
    let (top, left, bottom, right) = (
        p.u32()? as usize,
        p.u32()? as usize,
        p.u32()? as usize,
        p.u32()? as usize,
    );
    let (bottom, right) = (bottom.min(img.h), right.min(img.w));
    if top >= bottom || left >= right {
        return Err(Error::Bad("DNG TrimBounds outside the picture"));
    }
    let (w, n) = (right - left, img.n);
    let mut v = Vec::with_capacity(w * (bottom - top) * n);
    for y in top..bottom {
        v.extend_from_slice(&img.v[(y * img.w + left) * n..(y * img.w + right) * n]);
    }
    *img = Planes {
        w,
        h: bottom - top,
        n,
        v,
    };
    Ok(())
}

/// FixBadPixelsConstant (4) and FixBadPixelsList (5): each bad pixel of a Bayer mosaic made the
/// average of the good pixels of its colour nearest it.
fn bad_pixels(id: u32, p: &mut P, img: &mut Planes) -> Result<(), Error> {
    if img.n != 1 {
        return Ok(()); // the opcodes are for a mosaic: nothing to do on full colour
    }
    let (w, h) = (img.w, img.h);
    let mut bad = vec![false; w * h];
    let phase;
    if id == 4 {
        let constant = p.u32()?;
        phase = p.u32()? as usize;
        for (b, &v) in bad.iter_mut().zip(&img.v) {
            *b = v as u32 == constant;
        }
    } else {
        phase = p.u32()? as usize;
        let points = p.u32()? as usize;
        let rects = p.u32()? as usize;
        if points
            .checked_mul(8)
            .and_then(|a| rects.checked_mul(16).and_then(|b| a.checked_add(b)))
            .is_none_or(|need| need > p.left())
        {
            return Err(Error::Bad("DNG FixBadPixelsList cut short"));
        }
        for _ in 0..points {
            let (r, c) = (p.u32()? as usize, p.u32()? as usize);
            if r < h && c < w {
                bad[r * w + c] = true;
            }
        }
        for _ in 0..rects {
            let (t, l, b, r) = (
                p.u32()? as usize,
                p.u32()? as usize,
                p.u32()? as usize,
                p.u32()? as usize,
            );
            for y in t.min(h)..b.min(h) {
                for x in l.min(w)..r.min(w) {
                    bad[y * w + x] = true;
                }
            }
        }
    }
    // green where (row + column) is odd for phases 0 and 3, even for 1 and 2
    let green_odd = matches!(phase, 0 | 3);
    let near: &[(isize, isize)] = &[
        (-2, 0),
        (2, 0),
        (0, -2),
        (0, 2),
        (-2, -2),
        (-2, 2),
        (2, -2),
        (2, 2),
    ];
    let near_green: &[(isize, isize)] = &[
        (-1, -1),
        (-1, 1),
        (1, -1),
        (1, 1),
        (-2, 0),
        (2, 0),
        (0, -2),
        (0, 2),
    ];
    let src = img.v.clone();
    for y in 0..h {
        for x in 0..w {
            if !bad[y * w + x] {
                continue;
            }
            let green = ((x + y) % 2 == 1) == green_odd;
            let (mut sum, mut k) = (0u32, 0u32);
            for &(dy, dx) in if green { near_green } else { near } {
                let (yy, xx) = (y as isize + dy, x as isize + dx);
                if yy < 0 || xx < 0 || yy >= h as isize || xx >= w as isize {
                    continue;
                }
                let i = yy as usize * w + xx as usize;
                if !bad[i] {
                    sum += src[i] as u32;
                    k += 1;
                }
            }
            if let Some(v) = (sum + k / 2).checked_div(k) {
                img.v[y * w + x] = v as u16;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(ops: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
        let mut b = (ops.len() as u32).to_be_bytes().to_vec();
        for (id, flags, body) in ops {
            b.extend_from_slice(&id.to_be_bytes());
            b.extend_from_slice(&0x0103_0000u32.to_be_bytes());
            b.extend_from_slice(&flags.to_be_bytes());
            b.extend_from_slice(&(body.len() as u32).to_be_bytes());
            b.extend_from_slice(body);
        }
        b
    }

    fn be(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    fn ramp(w: usize, h: usize, n: usize) -> Planes {
        Planes {
            w,
            h,
            n,
            v: (0..w * h * n).map(|i| (i * 997 % 60000) as u16).collect(),
        }
    }

    #[test]
    fn area_opcodes_as_the_specification_says() {
        let mut img = ramp(6, 4, 1);
        let before = img.v.clone();
        // MapTable over the second row: every value to 7 (a table of one entry)
        let mut t = be(&[1, 0, 2, 6, 0, 1, 1, 1, 1]);
        t.extend_from_slice(&7u16.to_be_bytes());
        // ScalePerColumn of every second column from 1: halved
        let mut s = be(&[0, 1, 4, 6, 0, 1, 1, 2, 3]);
        for _ in 0..3 {
            s.extend_from_slice(&0.5f32.to_bits().to_be_bytes());
        }
        // DeltaPerRow on the last row: + 0.25
        let mut d = be(&[3, 0, 4, 6, 0, 1, 1, 1, 1]);
        d.extend_from_slice(&0.25f32.to_bits().to_be_bytes());
        apply(
            &list(&[(7, 0, t), (13, 0, s), (10, 0, d)]),
            &mut img,
            Stage::Two,
        )
        .unwrap();
        for y in 0..4 {
            for x in 0..6 {
                let mut want = before[y * 6 + x] as f64;
                if y == 1 {
                    want = 7.0;
                }
                if y < 4 && x % 2 == 1 {
                    want = (want * 0.5).round();
                }
                if y == 3 {
                    want = (want + 0.25 * 65535.0).round().min(65535.0);
                }
                assert!(
                    (img.v[y * 6 + x] as f64 - want).abs() <= 1.0,
                    "({x},{y}): {} for {want}",
                    img.v[y * 6 + x]
                );
            }
        }
        // a count that is not the area's: an error, not a guess
        let mut img = ramp(6, 4, 1);
        let mut bad = be(&[0, 0, 4, 6, 0, 1, 1, 1, 2]);
        bad.extend_from_slice(&[0; 8]);
        assert!(apply(&list(&[(10, 0, bad)]), &mut img, Stage::Two).is_err());
    }

    #[test]
    fn an_identity_warp_changes_nothing_and_unknown_opcodes_follow_their_flag() {
        let mut img = ramp(9, 7, 3);
        let before = img.v.clone();
        let mut w = 1u32.to_be_bytes().to_vec();
        for v in [1.0f64, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5] {
            w.extend_from_slice(&v.to_be_bytes());
        }
        let mut fish = 1u32.to_be_bytes().to_vec();
        for v in [1.0f64, 0.0, 0.0, 0.0, 0.5, 0.5] {
            fish.extend_from_slice(&v.to_be_bytes());
        }
        // WarpRectilinear2, optional and the identity: the WarpFisheye after it is skipped
        let mut w2 = 1u32.to_be_bytes().to_vec();
        for i in 0..15 {
            w2.extend_from_slice(&(if i == 0 { 1.0f64 } else { 0.0 }).to_be_bytes());
        }
        for v in [0.0f64, 0.0, 0.0, 1.0, 0.5, 0.5] {
            w2.extend_from_slice(&v.to_be_bytes());
        }
        w2.extend_from_slice(&0u32.to_be_bytes());
        let mut skipped = 1u32.to_be_bytes().to_vec();
        for v in [3.0f64, 0.0, 0.0, 0.0, 0.5, 0.5] {
            skipped.extend_from_slice(&v.to_be_bytes());
        }
        apply(
            &list(&[(1, 0, w), (14, 1, w2), (2, 0, skipped), (999, 1, vec![])]),
            &mut img,
            Stage::Three,
        )
        .unwrap();
        assert_eq!(img.v, before);
        assert!(
            apply(&list(&[(999, 0, vec![])]), &mut img, Stage::Three).is_err(),
            "not optional, not read here"
        );
        assert!(
            apply(&list(&[(2, 0, fish)]), &mut img, Stage::Two).is_err(),
            "a warp before demosaicing"
        );
        // a list that says more opcodes than it holds
        assert!(apply(&[0, 0, 0, 9], &mut img, Stage::Three).is_err());
    }

    #[test]
    fn bad_pixels_from_their_own_colour() {
        // a flat RGGB mosaic: red 100, greens 200, blue 300; three pixels broken
        let mut img = Planes {
            w: 8,
            h: 6,
            n: 1,
            v: vec![0; 48],
        };
        for y in 0..6 {
            for x in 0..8 {
                img.v[y * 8 + x] = match (y % 2, x % 2) {
                    (0, 0) => 100,
                    (1, 1) => 300,
                    _ => 200,
                };
            }
        }
        let good = img.v.clone();
        img.v[2 * 8 + 2] = 65535; // red, marked by the constant
        img.v[3 * 8 + 2] = 65535; // green
        apply(&list(&[(4, 0, be(&[65535, 0]))]), &mut img, Stage::One).unwrap();
        img.v[3 * 8 + 5] = 9; // blue, by the list
        apply(&list(&[(5, 0, be(&[0, 1, 0, 3, 5]))]), &mut img, Stage::One).unwrap();
        assert_eq!(img.v, good);
    }
}
