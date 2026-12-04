//! FLAC, decoded from its specification (RFC 9639): STREAMINFO, frames with their CRC-8 and
//! CRC-16 checked, constant / verbatim / fixed / LPC subframes, wasted bits, partitioned Rice
//! residuals with escapes, and the four channel assignments (independent, left/side, side/right,
//! mid/side). Lossless: the samples are exactly the ones encoded.

use crate::{Error, Sound};

/// Bits, most significant first.
struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<u32, Error> {
        let byte = *self.b.get(self.pos / 8).ok_or(Error::Short)?;
        let v = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Ok(v as u32)
    }
    fn bits(&mut self, n: u32) -> Result<u64, Error> {
        let mut v = 0u64;
        for _ in 0..n {
            v = v << 1 | self.bit()? as u64;
        }
        Ok(v)
    }
    fn signed(&mut self, n: u32) -> Result<i64, Error> {
        if n == 0 {
            return Ok(0);
        }
        let v = self.bits(n)? as i64;
        Ok(if v >> (n - 1) & 1 == 1 { v - (1i64 << n) } else { v })
    }
    fn unary(&mut self) -> Result<u32, Error> {
        let mut n = 0;
        while self.bit()? == 0 {
            n += 1;
            if n > 1 << 20 {
                return Err(Error::Bad("FLAC: a run of zeros past any sample"));
            }
        }
        Ok(n)
    }
    fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }
}

/// CRC-8, polynomial x^8 + x^2 + x + 1 (RFC 9639 9.1.8).
fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 };
        }
    }
    c
}

/// CRC-16, polynomial x^16 + x^15 + x^2 + 1 (RFC 9639 9.3).
fn crc16(b: &[u8]) -> u16 {
    let mut c = 0u16;
    for &x in b {
        c ^= (x as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { c << 1 ^ 0x8005 } else { c << 1 };
        }
    }
    c
}

const FIXED: [&[i64]; 5] = [&[], &[1], &[2, -1], &[3, -3, 1], &[4, -6, 4, -1]];

/// The residual of a subframe (RFC 9639 9.2.7), into `out` after the `order` warm-up samples.
fn residual(r: &mut Bits, out: &mut [i64], order: usize) -> Result<(), Error> {
    let method = r.bits(2)?;
    let (param_bits, escape) = match method {
        0 => (4, 15),
        1 => (5, 31),
        _ => return Err(Error::Bad("FLAC: residual coding method")),
    };
    let part_order = r.bits(4)? as u32;
    let n = out.len();
    let parts = 1usize << part_order;
    if !n.is_multiple_of(parts) || (n >> part_order) < order {
        return Err(Error::Bad("FLAC: partitions do not fit the block"));
    }
    let mut at = order;
    for p in 0..parts {
        let count = (n >> part_order) - if p == 0 { order } else { 0 };
        let k = r.bits(param_bits)? as u32;
        if k == escape {
            let raw = r.bits(5)? as u32;
            for _ in 0..count {
                out[at] = r.signed(raw)?;
                at += 1;
            }
        } else {
            for _ in 0..count {
                let q = r.unary()? as u64;
                let v = (q << k) | r.bits(k)?;
                out[at] = ((v >> 1) as i64) ^ -((v & 1) as i64);
                at += 1;
            }
        }
    }
    Ok(())
}

/// One subframe of `n` samples at `bps` bits.
fn subframe(r: &mut Bits, n: usize, bps: u32) -> Result<Vec<i64>, Error> {
    if r.bit()? != 0 {
        return Err(Error::Bad("FLAC: subframe padding"));
    }
    let kind = r.bits(6)? as u32;
    let wasted = if r.bit()? == 1 { r.unary()? + 1 } else { 0 };
    let bps = bps.checked_sub(wasted).ok_or(Error::Bad("FLAC: wasted bits"))?;
    let mut s = vec![0i64; n];
    match kind {
        0 => {
            let v = r.signed(bps)?;
            s.iter_mut().for_each(|x| *x = v);
        }
        1 => {
            for x in s.iter_mut() {
                *x = r.signed(bps)?;
            }
        }
        8..=12 => {
            let order = (kind - 8) as usize;
            if order > n {
                return Err(Error::Bad("FLAC: order past the block"));
            }
            for x in s.iter_mut().take(order) {
                *x = r.signed(bps)?;
            }
            residual(r, &mut s, order)?;
            let c = FIXED[order];
            for i in order..n {
                let pred: i64 = c.iter().enumerate().map(|(j, k)| k * s[i - 1 - j]).sum();
                s[i] += pred;
            }
        }
        32..=63 => {
            let order = (kind - 31) as usize;
            if order > n {
                return Err(Error::Bad("FLAC: order past the block"));
            }
            for x in s.iter_mut().take(order) {
                *x = r.signed(bps)?;
            }
            let precision = r.bits(4)? as u32 + 1;
            if precision == 16 {
                return Err(Error::Bad("FLAC: coefficient precision"));
            }
            let shift = r.signed(5)?;
            if shift < 0 {
                return Err(Error::Bad("FLAC: negative shift"));
            }
            let coef: Vec<i64> = (0..order).map(|_| r.signed(precision)).collect::<Result<_, _>>()?;
            residual(r, &mut s, order)?;
            for i in order..n {
                let pred: i64 = coef.iter().enumerate().map(|(j, c)| c * s[i - 1 - j]).sum();
                s[i] += pred >> shift;
            }
        }
        _ => return Err(Error::Bad("FLAC: subframe type")),
    }
    if wasted > 0 {
        s.iter_mut().for_each(|x| *x <<= wasted);
    }
    Ok(s)
}

pub fn is_flac(b: &[u8]) -> bool {
    b.starts_with(b"fLaC")
}

/// Decodes a FLAC file to its samples, channels interleaved, at the file's own bit depth.
pub fn decode(b: &[u8]) -> Result<Sound, Error> {
    if !is_flac(b) {
        return Err(Error::Bad("not FLAC"));
    }
    let mut at = 4;
    let (mut rate, mut channels, mut bits, mut total) = (0u32, 0u32, 0u32, 0u64);
    loop {
        let h = *b.get(at).ok_or(Error::Short)?;
        let len = u32::from_be_bytes([0, *b.get(at + 1).ok_or(Error::Short)?, *b.get(at + 2).ok_or(Error::Short)?, *b.get(at + 3).ok_or(Error::Short)?]) as usize;
        let body = b.get(at + 4..at + 4 + len).ok_or(Error::Short)?;
        if h & 0x7F == 0 && len >= 18 {
            let mut r = Bits { b: body, pos: 80 };
            rate = r.bits(20)? as u32;
            channels = r.bits(3)? as u32 + 1;
            bits = r.bits(5)? as u32 + 1;
            total = r.bits(36)?;
        }
        at += 4 + len;
        if h & 0x80 != 0 {
            break;
        }
    }
    if rate == 0 {
        return Err(Error::Bad("FLAC without STREAMINFO"));
    }
    let mut samples: Vec<i32> = Vec::with_capacity((total as usize).min(1 << 26) * channels as usize);
    while at + 2 <= b.len() {
        // a frame starts with its sync code
        if !(b[at] == 0xFF && b[at + 1] & 0xFE == 0xF8) {
            at += 1;
            continue;
        }
        let start = at;
        let mut r = Bits { b, pos: at * 8 + 16 };
        let bs_code = r.bits(4)? as u32;
        let rate_code = r.bits(4)? as u32;
        let chan = r.bits(4)? as u32;
        let size_code = r.bits(3)? as u32;
        r.bit()?;
        // the frame or sample number, coded as UTF-8 is
        let first = r.bits(8)? as u8;
        let extra = if first & 0x80 == 0 { 0 } else { (first.leading_ones() as usize).saturating_sub(1) };
        r.bits(8 * extra as u32)?;
        let block = match bs_code {
            1 => 192,
            2..=5 => 576 << (bs_code - 2),
            6 => r.bits(8)? as usize + 1,
            7 => r.bits(16)? as usize + 1,
            8..=15 => 256 << (bs_code - 8),
            _ => return Err(Error::Bad("FLAC: block size")),
        };
        match rate_code {
            12 => {
                r.bits(8)?;
            }
            13 | 14 => {
                r.bits(16)?;
            }
            _ => {}
        }
        let head_end = r.pos / 8;
        let crc = *b.get(head_end).ok_or(Error::Short)?;
        if crc8(&b[start..head_end]) != crc {
            // not a frame after all (a sync code inside the audio): look further
            at += 1;
            continue;
        }
        r.pos += 8;
        let bps = match size_code {
            0 => bits,
            1 => 8,
            2 => 12,
            4 => 16,
            5 => 20,
            6 => 24,
            7 => 32,
            _ => return Err(Error::Bad("FLAC: sample size")),
        };
        let n_ch = if chan <= 7 { chan + 1 } else { 2 };
        let mut chs: Vec<Vec<i64>> = Vec::with_capacity(n_ch as usize);
        for c in 0..n_ch {
            // the side channel has one bit more
            let extra = match (chan, c) {
                (8, 1) | (9, 0) | (10, 1) => 1,
                _ => 0,
            };
            chs.push(subframe(&mut r, block, bps + extra)?);
        }
        r.align();
        let end = r.pos / 8;
        let want = u16::from_be_bytes([*b.get(end).ok_or(Error::Short)?, *b.get(end + 1).ok_or(Error::Short)?]);
        if crc16(&b[start..end]) != want {
            return Err(Error::Bad("FLAC: a frame's CRC-16 does not match"));
        }
        match chan {
            8 => {
                for i in 0..block {
                    chs[1][i] = chs[0][i] - chs[1][i];
                }
            }
            9 => {
                for i in 0..block {
                    chs[0][i] += chs[1][i];
                }
            }
            10 => {
                for i in 0..block {
                    let (mid, side) = (chs[0][i], chs[1][i]);
                    let mid = (mid << 1) | (side & 1);
                    chs[0][i] = (mid + side) >> 1;
                    chs[1][i] = (mid - side) >> 1;
                }
            }
            _ => {}
        }
        for i in 0..block {
            for ch in &chs {
                samples.push(ch[i] as i32);
            }
        }
        at = end + 2;
    }
    Ok(Sound { rate, channels, bits, samples })
}
