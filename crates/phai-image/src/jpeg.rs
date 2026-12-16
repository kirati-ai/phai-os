//! JPEG, read from its specification (ITU-T T.81 | ISO/IEC 10918-1) with JFIF's colours (ITU-T
//! T.871): baseline and extended sequential Huffman (SOF0, SOF1) and progressive (SOF2) frames,
//! 8-bit samples, one (grey) or three (YCbCr) components with any sampling factors, restart
//! intervals. Not here: arithmetic coding, lossless, 12-bit, CMYK.

use crate::{Error, Image};

/// The zig-zag order (T.81 figure A.6): coefficient k of a block is at natural place ZZ[k].
const ZZ: [usize; 64] = [0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63];

/// A Huffman table (T.81 F.2.2.3): for each code length, the largest code and where its values
/// start.
#[derive(Clone, Default)]
struct Huffman {
    maxcode: [i32; 18],
    valptr: [i32; 17],
    mincode: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
    fn new(counts: &[u8; 16], values: Vec<u8>) -> Huffman {
        let mut h = Huffman { maxcode: [-1; 18], values, ..Default::default() };
        let (mut code, mut k) = (0i32, 0i32);
        for l in 1..=16 {
            let n = counts[l - 1] as i32;
            if n > 0 {
                h.valptr[l] = k;
                h.mincode[l] = code;
                code += n;
                k += n;
                h.maxcode[l] = code - 1;
            }
            code <<= 1;
        }
        h.maxcode[17] = i32::MAX;
        h
    }
}

/// The entropy-coded data, bit by bit (T.81 F.2.2.5: a 0xFF is followed by a stuffed 0x00).
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    buf: u32,
    n: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        if self.n == 0 {
            let mut b = 0u32;
            if self.at < self.data.len() {
                let v = self.data[self.at];
                if v == 0xFF {
                    let next = self.data.get(self.at + 1).copied().unwrap_or(0);
                    if next == 0 {
                        self.at += 2;
                        b = 0xFF;
                    }
                    // a marker: zeros from here (the scan ends or a restart comes)
                } else {
                    self.at += 1;
                    b = v as u32;
                }
            }
            self.buf = b;
            self.n = 8;
        }
        self.n -= 1;
        (self.buf >> self.n) & 1
    }

    fn bits(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit())
    }

    /// A value of `s` bits, extended to its sign (T.81 F.2.2.1). A size past 16 cannot be (8-bit
    /// samples have at most 11; a broken table may say 255): its bits give 0.
    fn receive_extend(&mut self, s: u32) -> i32 {
        if s == 0 || s > 16 {
            return 0;
        }
        let v = self.bits(s) as i32;
        if v < 1 << (s - 1) {
            v - (1 << s) + 1
        } else {
            v
        }
    }

    fn decode(&mut self, h: &Huffman) -> Result<u8, Error> {
        let mut code = self.bit() as i32;
        let mut l = 1;
        while l <= 16 && code > h.maxcode[l] {
            code = code << 1 | self.bit() as i32;
            l += 1;
        }
        if l > 16 {
            return Err(Error::Bad("JPEG Huffman code"));
        }
        let i = h.valptr[l] + code - h.mincode[l];
        h.values.get(i as usize).copied().ok_or(Error::Bad("JPEG Huffman value"))
    }

    /// Skips to the next RSTn marker and past it (a restart interval ends).
    fn restart(&mut self) {
        self.n = 0;
        while self.at + 1 < self.data.len() && !(self.data[self.at] == 0xFF && (0xD0..=0xD7).contains(&self.data[self.at + 1])) {
            self.at += 1;
        }
        self.at = (self.at + 2).min(self.data.len());
    }
}

#[derive(Clone, Default)]
struct Component {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    /// Blocks across and down, padded to whole MCUs.
    bw: usize,
    bh: usize,
    /// Blocks that hold the picture (not the padding).
    real_w: usize,
    real_h: usize,
    coef: Vec<[i32; 64]>,
    dc_pred: i32,
}

/// Decodes a JPEG to RGBA.
/// Decodes a JPEG to RGBA, refusing more than [`crate::MOST_PIXELS`].
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    decode_with(bytes, crate::MOST_PIXELS)
}

/// Decodes a JPEG to RGBA, refusing a frame of more than `most_pixels` before taking memory for it.
pub fn decode_with(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return Err(Error::Bad("not a JPEG"));
    }
    let mut q = [[1u16; 64]; 4];
    let mut dc = vec![Huffman::default(); 4];
    let mut ac = vec![Huffman::default(); 4];
    let mut comps: Vec<Component> = Vec::new();
    let (mut w, mut h, mut progressive, mut restart) = (0usize, 0usize, false, 0usize);
    let (mut hmax, mut vmax, mut mcux, mut mcuy) = (1usize, 1usize, 0usize, 0usize);
    let mut eobrun: u32;
    let mut at = 2;
    loop {
        // the next marker
        while at < bytes.len() && bytes[at] != 0xFF {
            at += 1;
        }
        while at < bytes.len() && bytes[at] == 0xFF {
            at += 1;
        }
        let Some(&m) = bytes.get(at) else { break };
        at += 1;
        if m == 0xD9 {
            break;
        }
        if (0xD0..=0xD7).contains(&m) || m == 0x01 {
            continue;
        }
        let len = u16::from_be_bytes([*bytes.get(at).ok_or(Error::Short)?, *bytes.get(at + 1).ok_or(Error::Short)?]) as usize;
        let seg = bytes.get(at + 2..at + len).ok_or(Error::Short)?;
        // the fixed part each segment read here must have (T.81 B.2.2, B.2.4.4, B.2.3): a
        // segment shorter than its own fields is broken, not a reason to read past it
        let least = match m {
            0xDD => 2,
            0xC0..=0xC2 => 6,
            0xDA => 1 + 2 * *seg.first().ok_or(Error::Short)? as usize + 3,
            _ => 0,
        };
        if seg.len() < least {
            return Err(Error::Short);
        }
        match m {
            0xDB => {
                let mut i = 0;
                while i < seg.len() {
                    let (pq, tq) = (seg[i] >> 4, (seg[i] & 3) as usize);
                    i += 1;
                    #[allow(clippy::needless_range_loop)] // k is both the table's place and the byte's
                    for k in 0..64 {
                        q[tq][k] = if pq == 0 { *seg.get(i + k).ok_or(Error::Short)? as u16 } else { u16::from_be_bytes([*seg.get(i + 2 * k).ok_or(Error::Short)?, *seg.get(i + 2 * k + 1).ok_or(Error::Short)?]) };
                    }
                    i += if pq == 0 { 64 } else { 128 };
                }
            }
            0xC4 => {
                let mut i = 0;
                while i + 17 <= seg.len() {
                    let (tc, th) = (seg[i] >> 4, (seg[i] & 3) as usize);
                    let mut counts = [0u8; 16];
                    counts.copy_from_slice(&seg[i + 1..i + 17]);
                    let n: usize = counts.iter().map(|c| *c as usize).sum();
                    let values = seg.get(i + 17..i + 17 + n).ok_or(Error::Short)?.to_vec();
                    let t = Huffman::new(&counts, values);
                    if tc == 0 {
                        dc[th] = t;
                    } else {
                        ac[th] = t;
                    }
                    i += 17 + n;
                }
            }
            0xDD => restart = u16::from_be_bytes([seg[0], seg[1]]) as usize,
            0xC0..=0xC2 => {
                // one frame per picture (T.81 B.2: a non-hierarchical JPEG has one SOF)
                if !comps.is_empty() {
                    return Err(Error::Bad("JPEG with two frames"));
                }
                if seg[0] != 8 {
                    return Err(Error::Bad("JPEG with other than 8-bit samples"));
                }
                progressive = m == 0xC2;
                h = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                w = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                let n = seg[5] as usize;
                if w == 0 || h == 0 || !(n == 1 || n == 3) {
                    return Err(Error::Bad("JPEG size or components"));
                }
                for c in 0..n {
                    let s = seg.get(6 + c * 3..9 + c * 3).ok_or(Error::Short)?;
                    comps.push(Component { id: s[0], h: (s[1] >> 4).max(1) as usize, v: (s[1] & 15).max(1) as usize, tq: (s[2] & 3) as usize, ..Default::default() });
                }
                hmax = comps.iter().map(|c| c.h).max().unwrap_or(1);
                vmax = comps.iter().map(|c| c.v).max().unwrap_or(1);
                mcux = w.div_ceil(8 * hmax);
                mcuy = h.div_ceil(8 * vmax);
                if w * h > most_pixels.min(crate::MOST_PIXELS) {
                    return Err(Error::Bad("JPEG larger than Phai reads"));
                }
                // every block of every component has its DC coefficient coded in some scan, with
                // a Huffman code of at least one bit (T.81 F.1.2.1, G.1.2.1): a file with fewer
                // bits than blocks cannot hold the picture its frame claims
                let blocks: usize = comps.iter().map(|c| (w * c.h).div_ceil(hmax).div_ceil(8) * (h * c.v).div_ceil(vmax).div_ceil(8)).sum();
                if blocks > (bytes.len() - at) * 8 {
                    return Err(Error::Bad("JPEG frame larger than its data"));
                }
                for c in comps.iter_mut() {
                    c.bw = mcux * c.h;
                    c.bh = mcuy * c.v;
                    c.real_w = (w * c.h).div_ceil(hmax).div_ceil(8);
                    c.real_h = (h * c.v).div_ceil(vmax).div_ceil(8);
                    c.coef = vec![[0; 64]; c.bw * c.bh];
                }
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err(Error::Bad("JPEG of a kind not read here (lossless or arithmetic)")),
            0xDA => {
                let ns = seg[0] as usize;
                let mut scan: Vec<(usize, usize, usize)> = Vec::new();
                for i in 0..ns {
                    let (cid, t) = (seg[1 + i * 2], seg[2 + i * 2]);
                    let ci = comps.iter().position(|c| c.id == cid).ok_or(Error::Bad("JPEG scan component"))?;
                    scan.push((ci, (t >> 4) as usize & 3, (t & 3) as usize));
                }
                let p = 1 + ns * 2;
                let (ss, se, ah, al) = (seg[p] as usize, seg[p + 1] as usize, (seg[p + 2] >> 4) as u32, (seg[p + 2] & 15) as u32);
                // the spectral selection is within the 64 coefficients (T.81 B.2.3: Ss 0-63,
                // Se Ss-63; a DC scan is 0-0) and the approximation within 0-13
                if se > 63 || ss > se || (progressive && ss == 0 && se != 0) || ah > 13 || al > 13 {
                    return Err(Error::Bad("JPEG scan's coefficients"));
                }
                let data_start = at + len;
                let mut bits = Bits { data: &bytes[data_start..], at: 0, buf: 0, n: 0 };
                for c in comps.iter_mut() {
                    c.dc_pred = 0;
                }
                eobrun = 0;
                // one block of component `ci` at (bx, by)
                let block = |comps: &mut [Component], bits: &mut Bits, eobrun: &mut u32, ci: usize, td: usize, ta: usize, bx: usize, by: usize| -> Result<(), Error> {
                    let c = &mut comps[ci];
                    let bi = by * c.bw + bx;
                    if !progressive {
                        let t = bits.decode(&dc[td])? as u32;
                        c.dc_pred = c.dc_pred.wrapping_add(bits.receive_extend(t));
                        let blk = &mut c.coef[bi];
                        blk[0] = c.dc_pred;
                        let mut k = 1;
                        while k < 64 {
                            let rs = bits.decode(&ac[ta])?;
                            let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
                            if s == 0 {
                                if r == 15 {
                                    k += 16;
                                    continue;
                                }
                                break;
                            }
                            k += r;
                            if k > 63 {
                                break;
                            }
                            blk[ZZ[k]] = bits.receive_extend(s);
                            k += 1;
                        }
                        return Ok(());
                    }
                    if ss == 0 {
                        // DC, first scan or refinement (T.81 G.1.2.1)
                        if ah == 0 {
                            let t = bits.decode(&dc[td])? as u32;
                            c.dc_pred = c.dc_pred.wrapping_add(bits.receive_extend(t));
                            c.coef[bi][0] = c.dc_pred.wrapping_shl(al);
                        } else if bits.bit() == 1 {
                            c.coef[bi][0] |= 1 << al;
                        }
                        return Ok(());
                    }
                    let blk = &mut c.coef[bi];
                    if ah == 0 {
                        // AC first scan (G.1.2.2)
                        if *eobrun > 0 {
                            *eobrun -= 1;
                            return Ok(());
                        }
                        let mut k = ss;
                        while k <= se {
                            let rs = bits.decode(&ac[ta])?;
                            let (r, s) = ((rs >> 4) as u32, (rs & 15) as u32);
                            if s == 0 {
                                if r < 15 {
                                    *eobrun = (1 << r) - 1 + bits.bits(r);
                                    break;
                                }
                                k += 16;
                                continue;
                            }
                            k += r as usize;
                            if k > 63 {
                                break;
                            }
                            blk[ZZ[k]] = bits.receive_extend(s).wrapping_mul(1 << al);
                            k += 1;
                        }
                        return Ok(());
                    }
                    // AC refinement (G.1.2.3): a bit for each coefficient already non-zero, new
                    // ones of size 1 placed past the zeros the run counts
                    let p1 = 1i32 << al;
                    let m1 = -1i32 << al;
                    let mut k = ss;
                    if *eobrun == 0 {
                        while k <= se {
                            let rs = bits.decode(&ac[ta])?;
                            let (mut r, s) = ((rs >> 4) as i32, (rs & 15) as u32);
                            let mut value = 0;
                            if s == 0 {
                                if r < 15 {
                                    *eobrun = (1 << r) + bits.bits(r as u32);
                                    break;
                                }
                            } else {
                                value = if bits.bit() == 1 { p1 } else { m1 };
                            }
                            while k <= se {
                                let z = ZZ[k];
                                if blk[z] != 0 {
                                    if bits.bit() == 1 && (blk[z] & p1) == 0 {
                                        blk[z] += if blk[z] >= 0 { p1 } else { m1 };
                                    }
                                } else {
                                    if r == 0 {
                                        if value != 0 {
                                            blk[z] = value;
                                        }
                                        k += 1;
                                        break;
                                    }
                                    r -= 1;
                                }
                                k += 1;
                            }
                        }
                    }
                    if *eobrun > 0 {
                        while k <= se {
                            let z = ZZ[k];
                            if blk[z] != 0 && bits.bit() == 1 && (blk[z] & p1) == 0 {
                                blk[z] += if blk[z] >= 0 { p1 } else { m1 };
                            }
                            k += 1;
                        }
                        *eobrun -= 1;
                    }
                    Ok(())
                };
                let mut count = 0usize;
                let tick = |bits: &mut Bits, comps: &mut [Component], eobrun: &mut u32, count: &mut usize| {
                    *count += 1;
                    if restart > 0 && (*count).is_multiple_of(restart) {
                        bits.restart();
                        for c in comps.iter_mut() {
                            c.dc_pred = 0;
                        }
                        *eobrun = 0;
                    }
                };
                if ns == 1 {
                    // one component: its blocks in raster order, the picture's own (A.2.2)
                    let (ci, td, ta) = scan[0];
                    let (rw, rh) = (comps[ci].real_w, comps[ci].real_h);
                    for by in 0..rh {
                        for bx in 0..rw {
                            block(&mut comps, &mut bits, &mut eobrun, ci, td, ta, bx, by)?;
                            tick(&mut bits, &mut comps, &mut eobrun, &mut count);
                        }
                    }
                } else {
                    for my in 0..mcuy {
                        for mx in 0..mcux {
                            for &(ci, td, ta) in &scan {
                                let (ch, cv) = (comps[ci].h, comps[ci].v);
                                for v in 0..cv {
                                    for hh in 0..ch {
                                        block(&mut comps, &mut bits, &mut eobrun, ci, td, ta, mx * ch + hh, my * cv + v)?;
                                    }
                                }
                            }
                            tick(&mut bits, &mut comps, &mut eobrun, &mut count);
                        }
                    }
                }
                // past the scan's data to the next marker that is not a restart
                let mut e = data_start + bits.at;
                while e + 1 < bytes.len() && !(bytes[e] == 0xFF && bytes[e + 1] != 0 && !(0xD0..=0xD7).contains(&bytes[e + 1])) {
                    e += 1;
                }
                at = e;
                continue;
            }
            _ => {}
        }
        at += len;
    }
    if comps.is_empty() {
        return Err(Error::Bad("JPEG without a frame"));
    }
    // each component's samples: dequantised, inverse DCT (T.81 A.3.3)
    let planes: Vec<(Vec<u8>, usize, usize)> = comps
        .iter()
        .map(|c| {
            let (pw, ph) = (c.bw * 8, c.bh * 8);
            let mut plane = vec![0u8; pw * ph];
            let qt = &q[c.tq];
            for by in 0..c.bh {
                for bx in 0..c.bw {
                    let blk = &c.coef[by * c.bw + bx];
                    let mut f = [0f32; 64];
                    for k in 0..64 {
                        f[ZZ[k]] = (blk[ZZ[k]] * qt[k] as i32) as f32;
                    }
                    let out = idct(&f);
                    for y in 0..8 {
                        for x in 0..8 {
                            plane[(by * 8 + y) * pw + bx * 8 + x] = (out[y * 8 + x] + 128.0).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
            (plane, pw, ph)
        })
        .collect();
    let mut rgba = vec![255u8; w * h * 4];
    // a component's sample at the picture's (x, y), its plane scaled by its sampling factors
    // (centred siting, bilinear between samples: T.871 and the usual "fancy" upsampling)
    let at_xy = |ci: usize, x: usize, y: usize| -> f32 {
        let c = &comps[ci];
        let (plane, pw, ph) = (&planes[ci].0, planes[ci].1, planes[ci].2);
        if c.h == hmax && c.v == vmax {
            return plane[y * pw + x] as f32;
        }
        let sx = ((x as f32 + 0.5) * c.h as f32 / hmax as f32 - 0.5).max(0.0);
        let sy = ((y as f32 + 0.5) * c.v as f32 / vmax as f32 - 0.5).max(0.0);
        let (x0, y0) = (sx.floor() as usize, sy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(pw - 1), (y0 + 1).min(ph - 1));
        let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
        let s = |xx: usize, yy: usize| plane[yy * pw + xx] as f32;
        (s(x0, y0) * (1.0 - fx) + s(x1, y0) * fx) * (1.0 - fy) + (s(x0, y1) * (1.0 - fx) + s(x1, y1) * fx) * fy
    };
    for y in 0..h {
        for x in 0..w {
            let o = (y * w + x) * 4;
            if comps.len() == 1 {
                let g = at_xy(0, x, y).round().clamp(0.0, 255.0) as u8;
                rgba[o..o + 3].copy_from_slice(&[g, g, g]);
            } else {
                let (yy, cb, cr) = (at_xy(0, x, y), at_xy(1, x, y) - 128.0, at_xy(2, x, y) - 128.0);
                let r = yy + 1.402 * cr;
                let g = yy - 0.344136 * cb - 0.714136 * cr;
                let b = yy + 1.772 * cb;
                rgba[o] = r.round().clamp(0.0, 255.0) as u8;
                rgba[o + 1] = g.round().clamp(0.0, 255.0) as u8;
                rgba[o + 2] = b.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(Image { width: w, height: h, rgba })
}

/// The 8 x 8 inverse DCT (T.81 A.3.3), separable, in natural order.
fn idct(f: &[f32; 64]) -> [f32; 64] {
    static COS: std::sync::OnceLock<[[f32; 8]; 8]> = std::sync::OnceLock::new();
    let c = COS.get_or_init(|| {
        let mut t = [[0f32; 8]; 8];
        for (x, row) in t.iter_mut().enumerate() {
            for (u, v) in row.iter_mut().enumerate() {
                let cu = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                *v = cu * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos() / 2.0;
            }
        }
        t
    });
    let mut tmp = [0f32; 64];
    for y in 0..8 {
        for x in 0..8 {
            tmp[y * 8 + x] = (0..8).map(|u| c[x][u] * f[y * 8 + u]).sum();
        }
    }
    let mut out = [0f32; 64];
    for x in 0..8 {
        for y in 0..8 {
            out[y * 8 + x] = (0..8).map(|v| c[y][v] * tmp[v * 8 + x]).sum();
        }
    }
    out
}
