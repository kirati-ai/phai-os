//! JPEG, read from its specification (ITU-T T.81 | ISO/IEC 10918-1) with JFIF's colours (ITU-T
//! T.871): baseline and extended sequential Huffman (SOF0, SOF1) and progressive (SOF2) frames,
//! 8-bit samples, one (grey), three (YCbCr, or RGB when Adobe's APP14 says so) or four (CMYK or
//! YCCK, Adobe's) components with any sampling factors, restart intervals. Not here: arithmetic
//! coding, lossless, 12-bit.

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
    /// The next 11 bits looked up at once: the code's length and its value (length 0: longer,
    /// or not a code; found bit by bit as F.2.2.3 does). Made by running that same search on
    /// each 11 bits, so a broken table decodes as it did bit by bit.
    fast: Vec<(u8, u8)>,
    /// The same 11 bits when they hold a code of value RS with S > 0 and its S extra bits too:
    /// the value extended to its sign (F.2.2.1) in the high 16 bits, R in bits 8 to 11, the
    /// length of code and bits together in the low 8; 0 when they do not.
    fast_ac: Vec<i32>,
}

/// How many bits [`Huffman::fast`] looks up at once.
const FAST_BITS: u32 = 11;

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
        h.fast = (0..1u32 << FAST_BITS)
            .map(|p| {
                let bit = |i: u32| (p >> (FAST_BITS - 1 - i)) as i32 & 1;
                let (mut code, mut l) = (bit(0), 1usize);
                while code > h.maxcode[l] {
                    if l == FAST_BITS as usize {
                        return (0, 0);
                    }
                    code = code << 1 | bit(l as u32);
                    l += 1;
                }
                let i = h.valptr[l] + code - h.mincode[l];
                match usize::try_from(i).ok().and_then(|i| h.values.get(i)) {
                    Some(v) => (l as u8, *v),
                    None => (0, 0),
                }
            })
            .collect();
        h.fast_ac = (0..1u32 << FAST_BITS)
            .map(|p| {
                let (len, rs) = h.fast[p as usize];
                let (r, sz) = ((rs >> 4) as i32, (rs & 15) as u32);
                if len == 0 || sz == 0 || len as u32 + sz > FAST_BITS {
                    return 0;
                }
                let v = ((p >> (FAST_BITS - len as u32 - sz)) & ((1 << sz) - 1)) as i32;
                let v = if v < 1 << (sz - 1) { v - (1 << sz) + 1 } else { v };
                (v << 16) | (r << 8) | (len as i32 + sz as i32)
            })
            .collect();
        h
    }
}

/// The entropy-coded data, bit by bit (T.81 F.2.2.5: a 0xFF is followed by a stuffed 0x00).
/// Up to 64 bits are taken ahead, never past a marker (where zeros follow), so `at` stays before
/// the marker that ends the scan or the restart interval.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    /// The bits taken and not yet used, the next one the highest.
    buf: u64,
    n: u32,
}

impl Bits<'_> {
    fn new(data: &[u8]) -> Bits<'_> {
        Bits { data, at: 0, buf: 0, n: 0 }
    }

    /// Takes bytes until more than 56 bits wait.
    fn fill(&mut self) {
        while self.n <= 56 {
            let mut b = 0u64;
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
                    b = v as u64;
                }
            }
            self.buf |= b << (56 - self.n);
            self.n += 8;
        }
    }

    fn bit(&mut self) -> u32 {
        if self.n == 0 {
            self.fill();
        }
        let v = (self.buf >> 63) as u32;
        self.buf <<= 1;
        self.n -= 1;
        v
    }

    /// `n` bits (at most 32), the first the highest.
    fn bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        if self.n < n {
            self.fill();
        }
        let v = (self.buf >> (64 - n)) as u32;
        self.buf <<= n;
        self.n -= n;
        v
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

    /// The [`Huffman::fast_ac`] entry of the next 11 bits (nothing taken), 0 for none.
    #[inline(always)]
    fn peek_ac(&mut self, h: &Huffman) -> i32 {
        if self.n < FAST_BITS {
            self.fill();
        }
        h.fast_ac.get((self.buf >> (64 - FAST_BITS)) as usize).copied().unwrap_or(0)
    }

    /// `n` bits passed over (`n` at most what [`Bits::peek_ac`] made wait).
    #[inline(always)]
    fn skip(&mut self, n: u32) {
        self.buf <<= n;
        self.n -= n;
    }

    fn decode(&mut self, h: &Huffman) -> Result<u8, Error> {
        if self.n < FAST_BITS {
            self.fill();
        }
        // a table the file never defined has no fast part: found bit by bit, as before
        let (len, value) = h.fast.get((self.buf >> (64 - FAST_BITS)) as usize).copied().unwrap_or((0, 0));
        if len > 0 {
            self.buf <<= len;
            self.n -= len as u32;
            return Ok(value);
        }
        // longer: the next 16 bits looked at once, the code's first l of them for l = 1, 2...
        // (the same search as bit by bit, F.2.2.3)
        if self.n < 16 {
            self.fill();
        }
        let peek = (self.buf >> 48) as i32;
        let mut l = 1;
        while l <= 16 && peek >> (16 - l) > h.maxcode[l] {
            l += 1;
        }
        if l > 16 {
            self.buf <<= 16;
            self.n -= 16;
            return Err(Error::Bad("JPEG Huffman code"));
        }
        let code = peek >> (16 - l);
        self.buf <<= l;
        self.n -= l as u32;
        let i = h.valptr[l] + code - h.mincode[l];
        h.values.get(i as usize).copied().ok_or(Error::Bad("JPEG Huffman value"))
    }

    /// Skips to the next RSTn marker and past it (a restart interval ends).
    fn restart(&mut self) {
        self.n = 0;
        self.buf = 0;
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
    /// A progressive frame's coefficients, every scan adding to them, made samples at the end.
    coef: Vec<[i32; 64]>,
    /// A sequential frame's samples (bw x 8 by bh x 8), each block made samples as soon as its
    /// scan has decoded it: its coefficients are never kept (a block not in any scan stays 128,
    /// the samples of a block of zeros).
    plane: Vec<u8>,
    dc_pred: i32,
}

/// A coefficient already non-zero given its correction bit (T.81 G.1.2.3): when the bit is 1 and
/// the coefficient does not hold `p1` yet, `p1` added away from 0 (`m1` is `-p1`). With no branch
/// on the bit, which a noisy picture makes as random as a coin (a branchless skip of the zeros was
/// tried too: faster on noise, a third slower on smooth pictures, not kept).
#[inline(always)]
fn refine(c: i32, bit: u32, p1: i32, m1: i32) -> i32 {
    let fix = (bit & ((c & p1) == 0) as u32) as i32;
    c.wrapping_add(fix * if c >= 0 { p1 } else { m1 })
}

/// A block's coefficients (natural order) dequantised by its table (zig-zag order) and made
/// samples (T.81 A.3.3); those at zig-zag places from `n` on are 0.
fn samples(blk: &[i32; 64], qt: &[u16; 64], n: usize) -> [u8; 64] {
    let mut f = [0i32; 64];
    for k in 0..n.min(64) {
        // a real coefficient is far inside 2^20 (T.81 A.3.4: 8-bit samples need 11 bits and a
        // table step); a broken file's is held there, so the IDCT's sums stay in i64
        f[ZZ[k]] = (blk[ZZ[k]] as i64 * qt[k] as i64).clamp(-(1 << 20), 1 << 20) as i32;
    }
    idct(&f)
}

/// A block's samples put in its place in a plane `pw` wide.
fn put_block(plane: &mut [u8], pw: usize, bx: usize, by: usize, out: &[u8; 64]) {
    for (y, row) in out.as_chunks::<8>().0.iter().enumerate() {
        let at = (by * 8 + y) * pw + bx * 8;
        plane[at..at + 8].copy_from_slice(row);
    }
}

/// Decodes a JPEG to RGBA.
/// Decodes a JPEG to RGBA, refusing more than [`crate::MOST_PIXELS`].
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    decode_with(bytes, crate::MOST_PIXELS)
}

/// Decodes a JPEG to RGBA, refusing a frame of more than `most_pixels` before taking memory for it.
pub fn decode_with(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    decode_cmyk(bytes, most_pixels, None)
}

/// [`decode_with`], CMYK's colours by `profile` (a CMYK profile's transform) when given.
pub fn decode_cmyk(bytes: &[u8], most_pixels: usize, profile: Option<&crate::icc::Transform>) -> Result<Image, Error> {
    decode_as(bytes, most_pixels, false, profile)
}

/// [`decode_with`], its three components taken as R, G, B when `rgb` (a TIFF's JPEG strips whose
/// photometric interpretation is RGB), else as the file says.
pub(crate) fn decode_as(bytes: &[u8], most_pixels: usize, rgb: bool, profile: Option<&crate::icc::Transform>) -> Result<Image, Error> {
    // Adobe's APP14 transform: 0 none (RGB or CMYK), 1 YCbCr, 2 YCCK
    let mut adobe: Option<u8> = None;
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
            0xEE if seg.len() >= 12 && seg.starts_with(b"Adobe") => adobe = Some(seg[11]),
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
                if w == 0 || h == 0 || !(n == 1 || n == 3 || n == 4) {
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
                    if progressive {
                        c.coef = vec![[0; 64]; c.bw * c.bh];
                    } else {
                        c.plane = vec![128; c.bw * 8 * c.bh * 8];
                    }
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
                let mut bits = Bits::new(&bytes[data_start..]);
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
                        // the block's coefficients, made samples below as soon as they are read
                        let mut blk = [0i32; 64];
                        blk[0] = c.dc_pred;
                        let mut k = 1;
                        while k < 64 {
                            // a code and its bits at once when both are in the next 11 bits; the same
                            // steps as below (a run past the block's end is left to them)
                            let e = bits.peek_ac(&ac[ta]);
                            if e != 0 && k + ((e >> 8) & 15) as usize <= 63 {
                                bits.skip((e & 255) as u32);
                                k += ((e >> 8) & 15) as usize;
                                blk[ZZ[k]] = e >> 16;
                                k += 1;
                                continue;
                            }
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
                        // every coefficient written is before k (a run of 16 zeros may take k past them);
                        // the table is the one in effect for this scan, as T.81 B.2.4.1 allows tables
                        // to change between scans
                        let pw = c.bw * 8;
                        put_block(&mut c.plane, pw, bx, by, &samples(&blk, &q[c.tq], k.min(64)));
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
                            let e = bits.peek_ac(&ac[ta]);
                            if e != 0 && k + ((e >> 8) & 15) as usize <= 63 {
                                bits.skip((e & 255) as u32);
                                k += ((e >> 8) & 15) as usize;
                                blk[ZZ[k]] = (e >> 16).wrapping_mul(1 << al);
                                k += 1;
                                continue;
                            }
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
                                    blk[z] = refine(blk[z], bits.bit(), p1, m1);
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
                            if blk[z] != 0 {
                                blk[z] = refine(blk[z], bits.bit(), p1, m1);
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
        .iter_mut()
        .map(|c| {
            let (pw, ph) = (c.bw * 8, c.bh * 8);
            if !progressive {
                return (std::mem::take(&mut c.plane), pw, ph);
            }
            let mut plane = vec![0u8; pw * ph];
            let qt = &q[c.tq];
            for by in 0..c.bh {
                for bx in 0..c.bw {
                    put_block(&mut plane, pw, bx, by, &samples(&c.coef[by * c.bw + bx], qt, 64));
                }
            }
            (plane, pw, ph)
        })
        .collect();
    let mut rgba = vec![255u8; w * h * 4];
    // A component's samples on one row of the picture, its plane scaled by its sampling factors
    // (centred siting, bilinear between samples: T.871 and the usual "fancy" upsampling). Where a
    // column's samples and weights fall is found once for the picture, where a row's once for
    // the row: the same sums as sample by sample, in the same order.
    let columns: Vec<Vec<(usize, usize, f32)>> = comps
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            if c.h == hmax && c.v == vmax {
                return Vec::new();
            }
            let pw = planes[ci].1;
            (0..w)
                .map(|x| {
                    let sx = ((x as f32 + 0.5) * c.h as f32 / hmax as f32 - 0.5).max(0.0);
                    let x0 = sx.floor() as usize;
                    (x0, (x0 + 1).min(pw - 1), sx - x0 as f32)
                })
                .collect()
        })
        .collect();
    let mut lines: Vec<Vec<f32>> = vec![vec![0f32; w]; comps.len()];
    // a plane row spread across the picture's width (the inner sums of the formula below), kept
    // for the next picture rows that blend it: two a component, by the plane row they hold
    let mut spread: Vec<[(usize, Vec<f32>); 2]> = comps.iter().map(|_| [(usize::MAX, vec![0f32; w]), (usize::MAX, vec![0f32; w])]).collect();
    // RGB as it is (Adobe transform 0, components named R, G, B, or a TIFF says so): decided once
    let as_rgb = rgb || adobe == Some(0) || (adobe.is_none() && comps.iter().map(|c| c.id).eq(*b"RGB"));
    // YCbCr (JFIF), the common case, made straight from the planes' bytes and the kept spread rows,
    // a row at a time, with no lines written between: Y at full size, Cb and Cr both at full size
    // (4:4:4) or both smaller (4:2:0, 4:2:2...); the same sums, so the same bytes
    let full = |c: &Component| c.h == hmax && c.v == vmax;
    let fused = comps.len() == 3 && !as_rgb && full(&comps[0]) && full(&comps[1]) == full(&comps[2]);
    // each smaller component's blend for this row: its two kept rows' places and fy
    let mut blend = [(0usize, 0usize, 0f32); 3];
    for y in 0..h {
        for (ci, line) in lines.iter_mut().enumerate() {
            let c = &comps[ci];
            let (plane, pw, ph) = (&planes[ci].0, planes[ci].1, planes[ci].2);
            if c.h == hmax && c.v == vmax {
                if fused {
                    continue;
                }
                for (v, s) in line.iter_mut().zip(&plane[y * pw..y * pw + w]) {
                    *v = *s as f32;
                }
                continue;
            }
            let sy = ((y as f32 + 0.5) * c.v as f32 / vmax as f32 - 0.5).max(0.0);
            let y0 = sy.floor() as usize;
            let y1 = (y0 + 1).min(ph - 1);
            let fy = sy - y0 as f32;
            // (r0[x0] (1 - fx) + r0[x1] fx) (1 - fy) + (r1[x0] (1 - fx) + r1[x1] fx) fy, its two
            // inner sums each the spread of a plane row, made once for every picture row it serves
            let kept = &mut spread[ci];
            for want in [y0, y1] {
                if kept[0].0 != want && kept[1].0 != want {
                    // the row not wanted now gives its place (rows only go down)
                    let slot = if kept[0].0 == y0 || kept[0].0 == y1 { 1 } else { 0 };
                    let r = &plane[want * pw..want * pw + pw];
                    if c.h * 2 == hmax {
                        spread_half(r, &columns[ci], &mut kept[slot].1);
                    } else {
                        for (v, &(x0, x1, fx)) in kept[slot].1.iter_mut().zip(&columns[ci]) {
                            *v = r[x0] as f32 * (1.0 - fx) + r[x1] as f32 * fx;
                        }
                    }
                    kept[slot].0 = want;
                }
            }
            let a0 = if kept[0].0 == y0 { 0 } else { 1 };
            let a1 = if kept[0].0 == y1 { 0 } else { 1 };
            if fused {
                blend[ci] = (a0, a1, fy);
                continue;
            }
            for ((v, s0), s1) in line.iter_mut().zip(&kept[a0].1).zip(&kept[a1].1) {
                *v = s0 * (1.0 - fy) + s1 * fy;
            }
        }
        if fused {
            let row = &mut rgba[y * w * 4..(y + 1) * w * 4];
            let at = |ci: usize| &planes[ci].0[y * planes[ci].1..y * planes[ci].1 + w];
            if full(&comps[1]) {
                ycc_full(row, at(0), at(1), at(2));
            } else {
                let (b, r) = (blend[1], blend[2]);
                let (sb, sr) = (&spread[1], &spread[2]);
                ycc_blend(row, at(0), [&sb[b.0].1, &sb[b.1].1], b.2, [&sr[r.0].1, &sr[r.1].1], r.2);
            }
            continue;
        }
        if comps.len() == 3 && !as_rgb {
            // YCbCr (JFIF), the common case, a row at a time
            let row = &mut rgba[y * w * 4..(y + 1) * w * 4];
            for (((px, &yy), &cb), &cr) in row.as_chunks_mut::<4>().0.iter_mut().zip(&lines[0]).zip(&lines[1]).zip(&lines[2]) {
                ycc(px, yy, cb, cr);
            }
            continue;
        }
        let at_xy = |ci: usize, x: usize, _y: usize| -> f32 { lines[ci][x] };
        for x in 0..w {
            let o = (y * w + x) * 4;
            if comps.len() == 1 {
                let g = to_u8(at_xy(0, x, y));
                rgba[o..o + 3].copy_from_slice(&[g, g, g]);
            } else if comps.len() == 4 {
                // CMYK (Adobe: stored inverted, as Photoshop writes it) or YCCK (YCbCr made
                // C, M, Y, then K); to RGB without a profile: each colour times what black leaves
                let mut v = [at_xy(0, x, y), at_xy(1, x, y), at_xy(2, x, y), at_xy(3, x, y)];
                if adobe == Some(2) {
                    let (yy, cb, cr) = (v[0], v[1] - 128.0, v[2] - 128.0);
                    v[0] = 255.0 - (yy + 1.402 * cr);
                    v[1] = 255.0 - (yy - 0.344136 * cb - 0.714136 * cr);
                    v[2] = 255.0 - (yy + 1.772 * cb);
                }
                let c = v.map(|s| to_u8(s) as u32);
                // inverted (Adobe): the stored value is how much of the colour is not there
                let inv = adobe.is_some();
                let ink = c.map(|s| if inv { 255 - s as u8 } else { s as u8 });
                if let Some(rgb) = profile.and_then(|t| t.cmyk(ink)) {
                    rgba[o..o + 3].copy_from_slice(&rgb);
                    continue;
                }
                let k = if inv { c[3] } else { 255 - c[3] };
                let f: fn(u32) -> u32 = if inv { |s| s } else { |s| 255 - s };
                for i in 0..3 {
                    rgba[o + i] = ((f(c[i]) * k + 127) / 255) as u8;
                }
            } else if as_rgb {
                for i in 0..3 {
                    rgba[o + i] = to_u8(at_xy(i, x, y));
                }
            } else {
                let (yy, cb, cr) = (at_xy(0, x, y), at_xy(1, x, y) - 128.0, at_xy(2, x, y) - 128.0);
                let r = yy + 1.402 * cr;
                let g = yy - 0.344136 * cb - 0.714136 * cr;
                let b = yy + 1.772 * cb;
                rgba[o] = to_u8(r);
                rgba[o + 1] = to_u8(g);
                rgba[o + 2] = to_u8(b);
            }
        }
    }
    Ok(Image { width: w, height: h, rgba })
}

/// A plane row of half the picture's width spread across it (4:2:0 and 4:2:2's chroma), the same
/// sums as `columns` gives sample by sample: with centred siting picture column `x` (from 1) falls
/// between plane samples `(x - 1) / 2` and the next, 3/4 of the way for an even `x` and 1/4 for an
/// odd one, weights exact in `f32`, so a pair of picture columns comes from each pair of
/// neighbouring samples with no table looked at. Column 0 and the columns at the right edge (whose
/// second sample is the last again) as the table says.
fn spread_half(r: &[u8], columns: &[(usize, usize, f32)], out: &mut [f32]) {
    let (w, pw) = (out.len(), r.len());
    // columns 1.. while (x - 1) / 2 + 1 < pw
    let fast_end = w.min((2 * pw).saturating_sub(1)).max(1);
    for (k, p) in r.windows(2).enumerate() {
        let x = 2 * k + 1;
        if x >= fast_end {
            break;
        }
        let (a, b) = (p[0] as f32, p[1] as f32);
        out[x] = a * 0.75 + b * 0.25;
        if x + 1 < fast_end {
            out[x + 1] = a * 0.25 + b * 0.75;
        }
    }
    for x in (0..1.min(w)).chain(fast_end..w) {
        let (x0, x1, fx) = columns[x];
        out[x] = r[x0] as f32 * (1.0 - fx) + r[x1] as f32 * fx;
    }
}

/// A row of YCbCr (T.871 7) made RGB, Y, Cb and Cr each a row of the planes at full size (4:4:4).
fn ycc_full(row: &mut [u8], y: &[u8], cb: &[u8], cr: &[u8]) {
    let n = (row.len() / 4).min(y.len()).min(cb.len()).min(cr.len());
    let (out, rest) = row[..n * 4].as_chunks_mut::<32>();
    let ((y8, yr), (b8, br), (r8, rr)) = (y[..n].as_chunks::<8>(), cb[..n].as_chunks::<8>(), cr[..n].as_chunks::<8>());
    for (((o, yy), b), r) in out.iter_mut().zip(y8).zip(b8).zip(r8) {
        ycc8(o, yy.map(f32::from), b.map(f32::from), r.map(f32::from));
    }
    for (((px, &yy), &b), &r) in rest.as_chunks_mut::<4>().0.iter_mut().zip(yr).zip(br).zip(rr) {
        ycc(px, yy as f32, b as f32, r as f32);
    }
}

/// A row of YCbCr made RGB, Cb and Cr each blended from two spread plane rows by `fy` (the
/// upsampling's outer sum, as the lines are made for the other cases).
fn ycc_blend(row: &mut [u8], y: &[u8], cb: [&[f32]; 2], fb: f32, cr: [&[f32]; 2], fr: f32) {
    let (gb, gr) = (1.0 - fb, 1.0 - fr);
    let n = (row.len() / 4).min(y.len()).min(cb[0].len()).min(cb[1].len()).min(cr[0].len()).min(cr[1].len());
    let (out, rest) = row[..n * 4].as_chunks_mut::<32>();
    let (y8, yr) = y[..n].as_chunks::<8>();
    let ((b0, b0r), (b1, b1r)) = (cb[0][..n].as_chunks::<8>(), cb[1][..n].as_chunks::<8>());
    let ((r0, r0r), (r1, r1r)) = (cr[0][..n].as_chunks::<8>(), cr[1][..n].as_chunks::<8>());
    let chroma = b0.iter().zip(b1).zip(r0.iter().zip(r1));
    for ((o, yy), ((b0, b1), (r0, r1))) in out.iter_mut().zip(y8).zip(chroma) {
        let b: [f32; 8] = std::array::from_fn(|k| b0[k] * gb + b1[k] * fb);
        let r: [f32; 8] = std::array::from_fn(|k| r0[k] * gr + r1[k] * fr);
        ycc8(o, yy.map(f32::from), b, r);
    }
    let chroma = b0r.iter().zip(b1r).zip(r0r.iter().zip(r1r));
    for ((px, &yy), ((b0, b1), (r0, r1))) in rest.as_chunks_mut::<4>().0.iter_mut().zip(yr).zip(chroma) {
        ycc(px, yy as f32, b0 * gb + b1 * fb, r0 * gr + r1 * fr);
    }
}

/// Eight pixels of YCbCr made RGB, alpha 255: the same sums as [`ycc`], rounded by [`to_u8_lane`]
/// so the compiler can do the eight side by side.
#[inline(always)]
fn ycc8(o: &mut [u8; 32], yy: [f32; 8], cb: [f32; 8], cr: [f32; 8]) {
    let px: [u32; 8] = std::array::from_fn(|k| {
        let (yy, cb, cr) = (yy[k], cb[k] - 128.0, cr[k] - 128.0);
        to_u8_lane(yy + 1.402 * cr) | to_u8_lane(yy - 0.344136 * cb - 0.714136 * cr) << 8 | to_u8_lane(yy + 1.772 * cb) << 16 | 0xFF00_0000
    });
    for (q, p) in o.as_chunks_mut::<4>().0.iter_mut().zip(px) {
        *q = p.to_le_bytes();
    }
}

/// One pixel of YCbCr made RGB (T.871 7), alpha left as it is.
#[inline(always)]
fn ycc(px: &mut [u8; 4], yy: f32, cb: f32, cr: f32) {
    let (cb, cr) = (cb - 128.0, cr - 128.0);
    px[0] = to_u8(yy + 1.402 * cr);
    px[1] = to_u8(yy - 0.344136 * cb - 0.714136 * cr);
    px[2] = to_u8(yy + 1.772 * cb);
}

/// [`to_u8`] in steps that need no float-to-integer conversion (whose saturating form the compiler
/// does one value at a time): the clamped sum plus 2^23 is rounded to the nearest integer by the
/// addition itself, one taken off where that went up (so truncated, as `as` does), and the integer
/// read from the low bits. The same byte as `to_u8` for every float (checked for all of them from
/// -300 to 600, and by `to_u8_lane_is_to_u8`).
#[inline(always)]
#[allow(clippy::manual_clamp)] // clamp keeps a NaN; this must give 0 for it, as `to_u8`
fn to_u8_lane(v: f32) -> u32 {
    const BIG: f32 = 8_388_608.0;
    // max and min (not clamp): a NaN, which no sample is, gives 0 as `to_u8` does
    let c = v.max(0.0).min(255.0) + 0.5;
    let r = c + BIG;
    let r = if r - BIG > c { r - 1.0 } else { r };
    r.to_bits() & 0xFF
}

/// A sample rounded to the nearest and held to 0..=255 (a value half way goes up, as `round` for these
/// values; `round` itself is a call into the C library on a baseline x86-64, a third of the colour
/// step's time).
#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 255.0) + 0.5) as u8
}

/// The 8 x 8 inverse DCT (T.81 A.3.3), separable, in natural order: each 1-D transform by Loeffler,
/// Ligtenberg and Moschytz's factorisation (12 multiplications), in integers with 13-bit cosines
/// and 2 bits kept between the passes, within the accuracy IEEE 1180 asks of an IDCT; the samples
/// level-shifted by 128 and clamped (T.81 A.3.1). Each pass in i32 when its eight inputs are all
/// within [`I32_SAFE`] (a photo's always are), else in i64, the same sums either way: a broken
/// file's coefficients (held within 2^20) cannot overflow it.
fn idct(f: &[i32; 64]) -> [u8; 64] {
    // a block of only its DC (a flat patch): every sample the value both passes give it, the
    // transform of (d, 0, ...) being d << BITS in each of its eight outputs
    if f[1..].iter().all(|v| *v == 0) {
        return [(descale64((f[0] as i64) << (PASS1 + BITS), BITS + PASS1 + 3) + 128).clamp(0, 255) as u8; 64];
    }
    // every input within I32_SAFE (a photo's always are): each pass eight transforms side by side
    // (idct_lanes), the rows too when the columns gave them within it; else column by column
    let mut ws = [0i32; 64];
    let lanes = f.iter().all(|v| v.abs() <= I32_SAFE);
    if lanes {
        let v: [[i16; 8]; 8] = std::array::from_fn(|r| std::array::from_fn(|c| f[r * 8 + c] as i16));
        let o = idct_lanes(&v, 1 << (BITS - PASS1 - 1), BITS - PASS1);
        if o.iter().flatten().all(|v| v.abs() <= I32_SAFE) {
            // the rows: lane i is row i, input k its column k
            let t: [[i16; 8]; 8] = std::array::from_fn(|k| std::array::from_fn(|i| o[i][k] as i16));
            let o = idct_lanes(&t, 1 << (BITS + PASS1 + 2), BITS + PASS1 + 3);
            let mut out = [0u8; 64];
            for (c, col) in o.iter().enumerate() {
                for (i, v) in col.iter().enumerate() {
                    out[i * 8 + c] = (v + 128).clamp(0, 255) as u8;
                }
            }
            return out;
        }
        for (r, row) in o.iter().enumerate() {
            ws[r * 8..r * 8 + 8].copy_from_slice(row);
        }
    }
    // columns, 2 more bits kept; a column of only its DC (most of a photo's) is that value
    for c in (0..8).filter(|_| !lanes) {
        let col = [f[c], f[8 + c], f[16 + c], f[24 + c], f[32 + c], f[40 + c], f[48 + c], f[56 + c]];
        if col[1..].iter().all(|v| *v == 0) {
            for r in 0..8 {
                ws[r * 8 + c] = col[0] << PASS1;
            }
            continue;
        }
        if col.iter().all(|v| v.abs() <= I32_SAFE) {
            let o = idct_1d_i32(col);
            for r in 0..8 {
                ws[r * 8 + c] = (o[r] + (1 << (BITS - PASS1 - 1))) >> (BITS - PASS1);
            }
        } else {
            // at most 169,352 x 2^20 / 2^11 after the shift: within i32
            let o = idct_1d_i64(col.map(|v| v as i64));
            for r in 0..8 {
                ws[r * 8 + c] = descale64(o[r], BITS - PASS1) as i32;
            }
        }
    }
    // rows, the factor 1/8 of the 2-D transform with the rest of the scale
    let mut out = [0u8; 64];
    for r in 0..8 {
        let row: [i32; 8] = ws[r * 8..r * 8 + 8].try_into().unwrap_or([0; 8]);
        // a row of only its first value: eight outputs of row[0] << BITS, as the transform gives
        if row[1..].iter().all(|v| *v == 0) {
            let v = (descale64((row[0] as i64) << BITS, BITS + PASS1 + 3) + 128).clamp(0, 255) as u8;
            out[r * 8..r * 8 + 8].fill(v);
            continue;
        }
        if row.iter().all(|v| v.abs() <= I32_SAFE) {
            let o = idct_1d_i32(row);
            for c in 0..8 {
                out[r * 8 + c] = (((o[c] + (1 << (BITS + PASS1 + 2))) >> (BITS + PASS1 + 3)) + 128).clamp(0, 255) as u8;
            }
        } else {
            let o = idct_1d_i64(row.map(|v| v as i64));
            for c in 0..8 {
                out[r * 8 + c] = (descale64(o[c], BITS + PASS1 + 3) + 128).clamp(0, 255) as u8;
            }
        }
    }
    out
}

/// Eight 1-D transforms side by side, lane i taking `v[0][i]`, `v[1][i]`... (inputs within
/// [`I32_SAFE`], so i16), each output `(x + round) >> shift`: the sums of [`idct_1d_i32`] with
/// every product of a sum multiplied out (z1 = (v2 + v6) F0.541 as v2 F0.541 + v6 F0.541, the
/// odd part's z1-z5 folded into one constant an input; constants within i16), the same integers
/// and none past 2^31 (at most 2^13 x 2 + 15,137 + 29,693 times 12,000). Each product is then of
/// an i16 input and an i16 constant, which a baseline x86-64 does eight at a time (pmullw and
/// pmulhw) where i32 by i32 it cannot (pmulld is SSE4.1). Checked against idct_1d_i32 by
/// `idct_lanes_is_idct_1d`.
#[inline(always)]
fn idct_lanes(v: &[[i16; 8]; 8], round: i32, shift: u32) -> [[i32; 8]; 8] {
    let mut o = [[0i32; 8]; 8];
    for i in 0..8 {
        let x = |k: usize| v[k][i] as i32;
        // even part: t2 = z1 - v6 F1.847, t3 = z1 + v2 F0.765, z1 = (v2 + v6) F0.541
        let t2 = x(2) * 4433 + x(6) * (4433 - 15137);
        let t3 = x(2) * (4433 + 6270) + x(6) * 4433;
        let t0 = (x(0) + x(4)) << BITS;
        let t1 = (x(0) - x(4)) << BITS;
        let (e10, e13, e11, e12) = (t0 + t3, t0 - t3, t1 + t2, t1 - t2);
        // odd part: a0-a3 of idct_1d with z1-z5 multiplied out
        let (o0, o1, o2, o3) = (x(7), x(5), x(3), x(1));
        let a0 = o0 * (2446 - 7373 - 16069 + 9633) + o1 * 9633 + o2 * (9633 - 16069) + o3 * (9633 - 7373);
        let a1 = o0 * 9633 + o1 * (16819 - 20995 - 3196 + 9633) + o2 * (9633 - 20995) + o3 * (9633 - 3196);
        let a2 = o0 * (9633 - 16069) + o1 * (9633 - 20995) + o2 * (25172 - 20995 - 16069 + 9633) + o3 * 9633;
        let a3 = o0 * (9633 - 7373) + o1 * (9633 - 3196) + o2 * 9633 + o3 * (12299 - 7373 - 3196 + 9633);
        let r = [e10 + a3, e11 + a2, e12 + a1, e13 + a0, e13 - a0, e12 - a1, e11 - a2, e10 - a3];
        for k in 0..8 {
            o[k][i] = (r[k] + round) >> shift;
        }
    }
    o
}

/// The cosines' scale: 13 bits.
const BITS: u32 = 13;
/// The bits kept between the two passes.
const PASS1: u32 = 2;
/// The largest input a pass takes in i32: an output of the 1-D transform is at most 169,352 times
/// its largest input (the sums of the constants' sizes along each path: 31,520 even, 137,832
/// odd), so 12,680 x 169,352 stays below 2^31 with the rounding added.
const I32_SAFE: i32 = 12_000;

fn descale64(x: i64, n: u32) -> i64 {
    (x + (1 << (n - 1))) >> n
}

/// One 1-D transform of eight values, scaled by 2^BITS (Loeffler, Ligtenberg and Moschytz), in
/// the type `$t`: the same sums for i32 and i64.
macro_rules! idct_1d {
    ($name:ident, $t:ty) => {
        #[inline(always)]
        fn $name(v: [$t; 8]) -> [$t; 8] {
            // cos and sin values of the factorisation times 2^13
            const F0_298: $t = 2446;
            const F0_390: $t = 3196;
            const F0_541: $t = 4433;
            const F0_765: $t = 6270;
            const F0_899: $t = 7373;
            const F1_175: $t = 9633;
            const F1_501: $t = 12299;
            const F1_847: $t = 15137;
            const F1_961: $t = 16069;
            const F2_053: $t = 16819;
            const F2_562: $t = 20995;
            const F3_072: $t = 25172;
            let z1 = (v[2] + v[6]) * F0_541;
            let t2 = z1 - v[6] * F1_847;
            let t3 = z1 + v[2] * F0_765;
            let t0 = (v[0] + v[4]) << BITS;
            let t1 = (v[0] - v[4]) << BITS;
            let (e10, e13, e11, e12) = (t0 + t3, t0 - t3, t1 + t2, t1 - t2);
            let (o0, o1, o2, o3) = (v[7], v[5], v[3], v[1]);
            let (z1, z2, z3, z4) = (o0 + o3, o1 + o2, o0 + o2, o1 + o3);
            let z5 = (z3 + z4) * F1_175;
            let (z1, z2) = (z1 * -F0_899, z2 * -F2_562);
            let (z3, z4) = (z3 * -F1_961 + z5, z4 * -F0_390 + z5);
            let a0 = o0 * F0_298 + z1 + z3;
            let a1 = o1 * F2_053 + z2 + z4;
            let a2 = o2 * F3_072 + z2 + z3;
            let a3 = o3 * F1_501 + z1 + z4;
            [e10 + a3, e11 + a2, e12 + a1, e13 + a0, e13 - a0, e12 - a1, e11 - a2, e10 - a3]
        }
    };
}
idct_1d!(idct_1d_i32, i32);
idct_1d!(idct_1d_i64, i64);


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_of_the_first_n_are_samples_of_all() {
        // blocks whose zig-zag places from n on are 0, n from 0 to 64, coefficients small and
        // large (past I32_SAFE once dequantised, and past the 2^20 hold), tables of 8 and 16 bits
        let mut seed = 3u32;
        let mut next = |m: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) % m
        };
        for round in 0..400 {
            let n = round % 65;
            let big = round % 3 == 0;
            let qt: [u16; 64] = std::array::from_fn(|_| if big { next(65536) as u16 } else { 1 + next(255) as u16 });
            let mut blk = [0i32; 64];
            for k in 0..n {
                blk[ZZ[k]] = next(if big { 70000 } else { 200 }) as i32 - if big { 35000 } else { 100 };
            }
            assert_eq!(samples(&blk, &qt, n), samples(&blk, &qt, 64), "round {round}");
        }
    }

    #[test]
    fn idct_lanes_is_idct_1d() {
        // random inputs within I32_SAFE, the ends of it, and sparse ones, both passes' rounding
        let mut seed = 11u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            seed >> 8
        };
        for round in 0..3000 {
            let v: [[i16; 8]; 8] = std::array::from_fn(|_| {
                std::array::from_fn(|_| match round % 4 {
                    0 => (next() % (2 * I32_SAFE as u32 + 1)) as i32 - I32_SAFE,
                    1 => [I32_SAFE, -I32_SAFE, 0][(next() % 3) as usize],
                    2 => if next() % 5 == 0 { (next() % 401) as i32 - 200 } else { 0 },
                    _ => (next() % 41) as i32 - 20,
                } as i16)
            });
            for (rnd, sh) in [(1 << (BITS - PASS1 - 1), BITS - PASS1), (1 << (BITS + PASS1 + 2), BITS + PASS1 + 3)] {
                let got = idct_lanes(&v, rnd, sh);
                for i in 0..8 {
                    let want = idct_1d_i32(std::array::from_fn(|k| v[k][i] as i32));
                    for k in 0..8 {
                        assert_eq!(got[k][i], (want[k] + rnd) >> sh, "round {round} lane {i} out {k}");
                    }
                }
            }
        }
    }

    #[test]
    fn refine_is_g_1_2_3() {
        // every coefficient from -40 to 40 and both bits, at each approximation 0 to 4
        for al in 0..5 {
            let (p1, m1) = (1i32 << al, -1i32 << al);
            for c in -40..=40 {
                for bit in 0..2u32 {
                    let want = if bit == 1 && (c & p1) == 0 { c + if c >= 0 { p1 } else { m1 } } else { c };
                    assert_eq!(refine(c, bit, p1, m1), want, "c {c} bit {bit} al {al}");
                }
            }
        }
    }

    #[test]
    fn to_u8_lane_is_to_u8() {
        // every 1/1024 from -300 to 600, each with its neighbours a float either side, and the ends
        let mut vs = vec![f32::MIN, -0.0, 0.0, f32::MAX, f32::INFINITY, f32::NEG_INFINITY, 0.5, 254.5, 255.5];
        for i in -300 * 1024..=600 * 1024 {
            let v = i as f32 / 1024.0;
            vs.extend([v, f32::from_bits(v.to_bits().wrapping_sub(1)), f32::from_bits(v.to_bits() + 1)]);
        }
        for v in vs {
            assert_eq!(to_u8_lane(v), to_u8(v) as u32, "{v:e}");
        }
    }

    #[test]
    fn ycc_rows_are_ycc_pixel_by_pixel() {
        // rows of every length about the eight a step takes, against `ycc` one pixel at a time
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as u8
        };
        for n in 0..40usize {
            let bytes: [Vec<u8>; 3] = std::array::from_fn(|_| (0..n).map(|_| next()).collect());
            // spread rows as `spread_half` makes them: sums of quarters
            let spread: [Vec<f32>; 4] = std::array::from_fn(|_| (0..n).map(|_| next() as f32 * 0.75 + next() as f32 * 0.25).collect());
            for fy in [0.0f32, 0.25, 0.75] {
                let mut want = vec![255u8; n * 4];
                let mut got = vec![0u8; n * 4];
                for (x, px) in want.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let blend = |a: &[f32], b: &[f32]| a[x] * (1.0 - fy) + b[x] * fy;
                    ycc(px, bytes[0][x] as f32, blend(&spread[0], &spread[1]), blend(&spread[2], &spread[3]));
                }
                got.fill(255);
                ycc_blend(&mut got, &bytes[0], [&spread[0], &spread[1]], fy, [&spread[2], &spread[3]], fy);
                assert_eq!(got, want, "blend n {n} fy {fy}");
            }
            let mut want = vec![255u8; n * 4];
            for (x, px) in want.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                ycc(px, bytes[0][x] as f32, bytes[1][x] as f32, bytes[2][x] as f32);
            }
            let mut got = vec![255u8; n * 4];
            ycc_full(&mut got, &bytes[0], &bytes[1], &bytes[2]);
            assert_eq!(got, want, "full n {n}");
        }
    }

    #[test]
    fn spread_half_is_the_table_s_sums() {
        // every width against plane rows as wide as the picture's MCUs make them, and narrower
        let mut seed = 1u32;
        for w in 1..200usize {
            for pw in [w.div_ceil(2), w.div_ceil(2) + 1, w.div_ceil(16) * 8, 1] {
                let pw = pw.max(1);
                let r: Vec<u8> = (0..pw)
                    .map(|_| {
                        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                        (seed >> 16) as u8
                    })
                    .collect();
                let columns: Vec<(usize, usize, f32)> = (0..w)
                    .map(|x| {
                        let sx = ((x as f32 + 0.5) * 1.0 / 2.0 - 0.5).max(0.0);
                        let x0 = (sx.floor() as usize).min(pw - 1);
                        (x0, (x0 + 1).min(pw - 1), sx - sx.floor())
                    })
                    .collect();
                let want: Vec<f32> = columns.iter().map(|&(x0, x1, fx)| r[x0] as f32 * (1.0 - fx) + r[x1] as f32 * fx).collect();
                let mut got = vec![f32::NAN; w];
                spread_half(&r, &columns, &mut got);
                assert!(got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()), "w {w} pw {pw}");
            }
        }
    }

    /// The i32 pass gives what the i64 one gives for every input within I32_SAFE, the corners
    /// (where a linear transform is largest) and random values alike.
    #[test]
    fn idct_i32_is_the_i64_one_within_its_range() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut inputs: Vec<[i32; 8]> = (0..256u32).map(|s| std::array::from_fn(|i| if (s >> i) & 1 == 1 { I32_SAFE } else { -I32_SAFE })).collect();
        inputs.extend((0..20_000).map(|_| std::array::from_fn(|_| (next() % (2 * I32_SAFE as u64 + 1)) as i32 - I32_SAFE)));
        for v in inputs {
            let wide = idct_1d_i64(v.map(|x| x as i64));
            assert_eq!(idct_1d_i32(v).map(|x| x as i64), wide, "{v:?}");
            assert!(wide.iter().all(|x| x.abs() + (1 << 17) < i32::MAX as i64));
        }
        // a whole block either way: values past I32_SAFE take i64 and still give samples
        let mut f = [0i32; 64];
        f[0] = 1 << 20;
        f[9] = -(1 << 20);
        let _ = idct(&f);
    }
}
