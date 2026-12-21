//! Lossless JPEG (ITU-T T.81 Annex H, process 14: Huffman, predictors 1 to 7, 2 to 16 bits a
//! sample), as DNG stores raw pictures in it (DNG 1.7.1.0, Compression 7). Each component's
//! sampling factors are 1 (as every DNG writer uses); the samples come out in the frame's order,
//! row by row, each pixel's components together, as DNG reads them ("only the total sample counts
//! need to match").
//!
//! Every length is checked against the data, the frame's size against the caller's limit before
//! memory is taken; a broken stream gives an [`Error`], or (cut short) zeros past where it ends,
//! never a panic.

use crate::Error;

/// A decoded lossless frame: `width` × `height` pixels of `components` samples each.
pub struct Lossless {
    pub width: usize,
    pub height: usize,
    pub components: usize,
    pub precision: u32,
    pub samples: Vec<u16>,
}

/// A Huffman table (T.81 C, F.2.2.3), with a direct look-up for codes of up to 9 bits.
#[derive(Clone)]
struct Huffman {
    /// Indexed by the next 9 bits: (code length, value); length 0 for a longer code.
    fast: Vec<(u8, u8)>,
    maxcode: [i32; 18],
    valptr: [i32; 17],
    mincode: [i32; 17],
    values: Vec<u8>,
}

const FAST: u32 = 9;

impl Huffman {
    fn new(counts: &[u8; 16], values: Vec<u8>) -> Huffman {
        let mut h = Huffman {
            fast: vec![(0, 0); 1 << FAST],
            maxcode: [-1; 18],
            valptr: [0; 17],
            mincode: [0; 17],
            values,
        };
        let (mut code, mut k) = (0i32, 0i32);
        for l in 1..=16usize {
            let n = counts[l - 1] as i32;
            if n > 0 {
                h.valptr[l] = k;
                h.mincode[l] = code;
                for i in 0..n {
                    let c = code + i;
                    if l as u32 <= FAST && c < 1 << l {
                        if let Some(&v) = h.values.get((k + i) as usize) {
                            let first = (c as usize) << (FAST as usize - l);
                            for e in &mut h.fast[first..first + (1 << (FAST as usize - l))] {
                                *e = (l as u8, v);
                            }
                        }
                    }
                }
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

/// The entropy-coded data (T.81 F.2.2.5: 0xFF is followed by a stuffed 0x00; a marker ends it,
/// and zeros come after).
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    buf: u64,
    n: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.n <= 56 {
            let mut b = 0u64;
            if let Some(&v) = self.data.get(self.at) {
                if v == 0xFF {
                    if self.data.get(self.at + 1) == Some(&0) {
                        self.at += 2;
                        b = 0xFF;
                    }
                    // a marker: zeros from here, the place kept
                } else {
                    self.at += 1;
                    b = v as u64;
                }
            }
            self.buf |= b << (56 - self.n);
            self.n += 8;
        }
    }

    fn peek(&mut self, k: u32) -> u32 {
        if self.n < k {
            self.fill();
        }
        (self.buf >> (64 - k)) as u32
    }

    fn skip(&mut self, k: u32) {
        self.buf <<= k;
        self.n -= k;
    }

    fn bits(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        let v = self.peek(k);
        self.skip(k);
        v
    }

    fn decode(&mut self, h: &Huffman) -> Result<u8, Error> {
        let (l, v) = h.fast[self.peek(FAST) as usize];
        if l > 0 {
            self.skip(l as u32);
            return Ok(v);
        }
        let mut l = FAST as usize + 1;
        let mut code = self.peek(l as u32) as i32;
        while l <= 16 && code > h.maxcode[l] {
            l += 1;
            code = self.peek(l as u32) as i32;
        }
        if l > 16 {
            return Err(Error::Bad("lossless JPEG Huffman code"));
        }
        self.skip(l as u32);
        let i = h.valptr[l] + code - h.mincode[l];
        h.values
            .get(i as usize)
            .copied()
            .ok_or(Error::Bad("lossless JPEG Huffman value"))
    }

    /// Past the next RSTn marker (a restart interval ends; T.81 E.2.4).
    fn restart(&mut self) {
        self.buf = 0;
        self.n = 0;
        while self.at + 1 < self.data.len()
            && !(self.data[self.at] == 0xFF && (0xD0..=0xD7).contains(&self.data[self.at + 1]))
        {
            self.at += 1;
        }
        self.at = (self.at + 2).min(self.data.len());
    }
}

/// The difference coded for one sample (T.81 H.1.2.2, Table H.2): category 16 is 32768 and has no
/// more bits, unless `dng_1_0` (DNG 1.7.1.0 appendix A, compatibility issue 2: Adobe's writers
/// before DNG 1.1 stored 16 bits after it).
fn difference(bits: &mut Bits, h: &Huffman, dng_1_0: bool) -> Result<i32, Error> {
    let s = bits.decode(h)? as u32;
    Ok(match s {
        0 => 0,
        1..=15 => {
            let v = bits.bits(s) as i32;
            if v < 1 << (s - 1) {
                v - (1 << s) + 1
            } else {
                v
            }
        }
        16 if dng_1_0 => {
            let v = bits.bits(16) as i32;
            if v < 1 << 15 {
                v - 65535
            } else {
                v
            }
        }
        16 => 32768,
        _ => return Err(Error::Bad("lossless JPEG difference category")),
    })
}

/// Decodes a lossless JPEG (SOF3) of at most `most_samples` samples.
pub fn decode(bytes: &[u8], most_samples: usize, dng_1_0: bool) -> Result<Lossless, Error> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return Err(Error::Bad("not a JPEG"));
    }
    let mut tables: Vec<Option<Huffman>> = vec![None; 4];
    let mut frame: Option<Lossless> = None;
    let mut ids: Vec<u8> = Vec::new();
    let mut restart = 0usize;
    let mut scanned = false;
    let mut at = 2;
    loop {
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
        let len = u16::from_be_bytes([
            *bytes.get(at).ok_or(Error::Short)?,
            *bytes.get(at + 1).ok_or(Error::Short)?,
        ]) as usize;
        if len < 2 {
            return Err(Error::Bad("JPEG segment length"));
        }
        let seg = bytes.get(at + 2..at + len).ok_or(Error::Short)?;
        match m {
            0xC4 => {
                let mut i = 0;
                while i + 17 <= seg.len() {
                    let th = (seg[i] & 3) as usize;
                    let mut counts = [0u8; 16];
                    counts.copy_from_slice(&seg[i + 1..i + 17]);
                    let n: usize = counts.iter().map(|c| *c as usize).sum();
                    let values = seg.get(i + 17..i + 17 + n).ok_or(Error::Short)?.to_vec();
                    tables[th] = Some(Huffman::new(&counts, values));
                    i += 17 + n;
                }
            }
            0xDD => {
                restart = u16::from_be_bytes([
                    *seg.first().ok_or(Error::Short)?,
                    *seg.get(1).ok_or(Error::Short)?,
                ]) as usize
            }
            0xC3 => {
                if frame.is_some() {
                    return Err(Error::Bad("JPEG with two frames"));
                }
                if seg.len() < 6 {
                    return Err(Error::Short);
                }
                let p = seg[0] as u32;
                let h = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                let w = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                let n = seg[5] as usize;
                if !(2..=16).contains(&p)
                    || w == 0
                    || h == 0
                    || n == 0
                    || n > 4
                    || seg.len() < 6 + 3 * n
                {
                    return Err(Error::Bad("lossless JPEG frame"));
                }
                for c in 0..n {
                    let s = &seg[6 + 3 * c..9 + 3 * c];
                    if s[1] != 0x11 {
                        return Err(Error::Bad(
                            "lossless JPEG with sampling factors other than 1",
                        ));
                    }
                    ids.push(s[0]);
                }
                let total = w
                    .checked_mul(h)
                    .and_then(|v| v.checked_mul(n))
                    .filter(|&t| t <= most_samples)
                    .ok_or(Error::Bad("lossless JPEG larger than the limit"))?;
                // every sample's difference has a code of at least one bit
                if total > (bytes.len() - at) * 8 {
                    return Err(Error::Bad("lossless JPEG frame larger than its data"));
                }
                frame = Some(Lossless {
                    width: w,
                    height: h,
                    components: n,
                    precision: p,
                    samples: vec![0; total],
                });
            }
            0xC0..=0xC2 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Err(Error::Bad("not a lossless Huffman JPEG"))
            }
            0xDA => {
                let f = frame
                    .as_mut()
                    .ok_or(Error::Bad("JPEG scan before its frame"))?;
                let ns = *seg.first().ok_or(Error::Short)? as usize;
                if ns == 0 || ns > f.components || seg.len() < 1 + 2 * ns + 3 {
                    return Err(Error::Bad("lossless JPEG scan"));
                }
                let mut comps = Vec::with_capacity(ns);
                for i in 0..ns {
                    let ci = ids
                        .iter()
                        .position(|&id| id == seg[1 + 2 * i])
                        .ok_or(Error::Bad("JPEG scan component"))?;
                    let t = tables[(seg[2 + 2 * i] >> 4) as usize & 3]
                        .clone()
                        .ok_or(Error::Bad("lossless JPEG without its Huffman table"))?;
                    comps.push((ci, t));
                }
                let pred = seg[1 + 2 * ns] as u32;
                let pt = (seg[3 + 2 * ns] & 15) as u32;
                if !(1..=7).contains(&pred) || pt >= f.precision {
                    return Err(Error::Bad("lossless JPEG predictor"));
                }
                let mut bits = Bits {
                    data: &bytes[at + len..],
                    at: 0,
                    buf: 0,
                    n: 0,
                };
                scan(f, &comps, pred, pt, restart, &mut bits, dng_1_0)?;
                at += len + bits.at;
                scanned = true;
                continue;
            }
            _ => {}
        }
        at += len;
    }
    let mut f = frame.ok_or(Error::Bad("JPEG without a frame"))?;
    if !scanned {
        return Err(Error::Bad("JPEG without a scan"));
    }
    f.samples.shrink_to_fit();
    Ok(f)
}

/// One scan: its components' samples, predicted (T.81 H.1.2.1) and their differences added.
fn scan(
    f: &mut Lossless,
    comps: &[(usize, Huffman)],
    pred: u32,
    pt: u32,
    restart: usize,
    bits: &mut Bits,
    dng_1_0: bool,
) -> Result<(), Error> {
    let (w, h, n) = (f.width, f.height, f.components);
    let first = 1i32 << (f.precision - pt - 1);
    let s = &mut f.samples;
    // the restart interval in MCUs (one pixel each here); 0 is none
    let mut left_in_interval = restart;
    let mut fresh = true; // the first row of the scan or of a restart interval
    for y in 0..h {
        for x in 0..w {
            if restart > 0 {
                if left_in_interval == 0 {
                    bits.restart();
                    left_in_interval = restart;
                    fresh = true;
                }
                left_in_interval -= 1;
            }
            for (ci, t) in comps {
                let i = (y * w + x) * n + ci;
                let ra = |s: &[u16]| s[i - n] as i32;
                let rb = |s: &[u16]| s[i - w * n] as i32;
                let p = if fresh && x == 0 {
                    first
                } else if fresh || y == 0 {
                    ra(s)
                } else if x == 0 {
                    rb(s)
                } else {
                    let (a, b, c) = (ra(s), rb(s), s[i - w * n - n] as i32);
                    match pred {
                        1 => a,
                        2 => b,
                        3 => c,
                        4 => a + b - c,
                        5 => a + ((b - c) >> 1),
                        6 => b + ((a - c) >> 1),
                        _ => (a + b) >> 1,
                    }
                };
                let d = difference(bits, t, dng_1_0)?;
                s[i] = (p + d) as u16;
            }
        }
        // a restart interval is whole rows (T.81 H.1.1): the row after one starts a fresh one
        if restart == 0 || left_in_interval != 0 {
            fresh = false;
        }
    }
    if pt > 0 {
        for (ci, _) in comps {
            for v in s.iter_mut().skip(*ci).step_by(n) {
                *v <<= pt;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/data")
                .join(name),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn samples(name: &str) -> Vec<u16> {
        data(name)
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect()
    }

    /// Exactly the samples written (tests/data/make_dng.py encodes them from T.81 Annex H).
    #[test]
    fn every_sample_back() {
        let l = decode(&data("ljpeg_cat16.ljpg"), 1 << 20, false).unwrap();
        assert_eq!(
            (l.width, l.height, l.components, l.precision),
            (16, 2, 1, 16)
        );
        assert_eq!(
            l.samples,
            samples("ljpeg_cat16.u16"),
            "category 16 has no bits after it"
        );
        let old = decode(&data("ljpeg_cat16_dng10.ljpg"), 1 << 20, true).unwrap();
        assert_eq!(
            old.samples,
            samples("ljpeg_cat16.u16"),
            "DNG 1.0's 16 bits after category 16"
        );
        let three = decode(&data("ljpeg_3c12.ljpg"), 1 << 20, false).unwrap();
        assert_eq!(
            (three.width, three.height, three.components, three.precision),
            (9, 10, 3, 12)
        );
        assert_eq!(
            three.samples,
            samples("ljpeg_3c12.u16"),
            "predictor 7 and restart intervals"
        );
        // more samples than the caller allows: refused before memory
        assert!(decode(&data("ljpeg_3c12.ljpg"), 100, false).is_err());
    }

    /// Cut at every length and bytes changed: an error or samples, never a panic.
    #[test]
    fn broken_streams() {
        for name in ["ljpeg_cat16.ljpg", "ljpeg_3c12.ljpg"] {
            let b = data(name);
            for n in 0..b.len() {
                let _ = decode(&b[..n], 1 << 20, false);
            }
            let mut seed = 0x2545_F491_4F6C_DD1Du64;
            for _ in 0..2000 {
                let mut m = b.clone();
                for _ in 0..1 + seed % 4 {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let at = seed as usize % m.len();
                    m[at] = (seed >> 32) as u8;
                }
                let _ = decode(&m, 1 << 20, seed.is_multiple_of(2));
            }
        }
    }
}
