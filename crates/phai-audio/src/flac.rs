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

/// What a FLAC file's STREAMINFO says (RFC 9639 8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Info {
    pub rate: u32,
    pub channels: u32,
    pub bits: u32,
    /// Samples a channel in the whole stream; 0: not known.
    pub total: u64,
    /// The block sizes the stream uses (equal in a fixed-blocksize stream, but for its last frame).
    pub min_block: u32,
    pub max_block: u32,
}

/// One frame decoded: the number of its first sample (per channel) and its samples, channels
/// interleaved, at the stream's own bit depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub first: u64,
    pub samples: Vec<i32>,
}

/// A frame's header (RFC 9639 9.1) read and checked by its CRC-8: how long its block is, how many
/// channels and how they are coded, its bits a sample, the number of its first sample, and where
/// its subframes begin (in bits).
struct Head {
    block: usize,
    chan: u32,
    bps: u32,
    first: u64,
    body_bit: usize,
}

/// The header of a frame that would start at byte `at`, if one does: its sync code, no reserved
/// value in it (a sync code inside the audio is not a frame), its CRC-8 right.
fn head(b: &[u8], at: usize, info: &Info) -> Option<Head> {
    if at + 4 > b.len() || !(b[at] == 0xFF && b[at + 1] & 0xFE == 0xF8) {
        return None;
    }
    let variable = b[at + 1] & 1 == 1;
    let mut r = Bits { b, pos: at * 8 + 16 };
    let bs_code = r.bits(4).ok()? as u32;
    let rate_code = r.bits(4).ok()? as u32;
    let chan = r.bits(4).ok()? as u32;
    let size_code = r.bits(3).ok()? as u32;
    if bs_code == 0 || rate_code == 15 || chan > 10 || size_code == 3 || r.bit().ok()? != 0 {
        return None;
    }
    // the frame or sample number, coded as UTF-8 codes a character (9.1.5)
    let lead = r.bits(8).ok()? as u8;
    let extra = match lead.leading_ones() {
        0 => 0,
        n @ 2..=7 => n as usize - 1,
        _ => return None,
    };
    let mut number = (lead & (0x7F >> extra)) as u64;
    for _ in 0..extra {
        let c = r.bits(8).ok()? as u8;
        if c & 0xC0 != 0x80 {
            return None;
        }
        number = number << 6 | (c & 0x3F) as u64;
    }
    let block = match bs_code {
        1 => 192,
        2..=5 => 576 << (bs_code - 2),
        6 => r.bits(8).ok()? as usize + 1,
        7 => r.bits(16).ok()? as usize + 1,
        _ => 256 << (bs_code - 8),
    };
    match rate_code {
        12 => {
            r.bits(8).ok()?;
        }
        13 | 14 => {
            r.bits(16).ok()?;
        }
        _ => {}
    }
    let head_end = r.pos / 8;
    let crc = *b.get(head_end)?;
    if crc8(&b[at..head_end]) != crc {
        return None;
    }
    let bps = match size_code {
        0 => info.bits,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        _ => 32,
    };
    // a fixed-blocksize stream numbers its frames, a variable one its samples (9.1.5)
    let first = if variable { number } else { number * info.max_block.max(1) as u64 };
    Some(Head { block, chan, bps, first, body_bit: (head_end + 1) * 8 })
}

/// A FLAC stream read a frame at a time (for a player that must not hold a whole song decoded):
/// the bytes are the caller's, given to each call, so the reader keeps only where it is.
#[derive(Debug, Clone)]
pub struct Reader {
    pub info: Info,
    /// Where the next frame is looked for.
    at: usize,
    /// Where the first frame begins (after the metadata).
    start: usize,
}

impl Reader {
    /// The metadata blocks read (RFC 9639 8): STREAMINFO's numbers kept, the rest stepped over.
    pub fn open(b: &[u8]) -> Result<Reader, Error> {
        if !is_flac(b) {
            return Err(Error::Bad("not FLAC"));
        }
        let mut at = 4;
        let mut info = Info::default();
        loop {
            let h = *b.get(at).ok_or(Error::Short)?;
            let len = u32::from_be_bytes([0, *b.get(at + 1).ok_or(Error::Short)?, *b.get(at + 2).ok_or(Error::Short)?, *b.get(at + 3).ok_or(Error::Short)?]) as usize;
            let body = b.get(at + 4..at + 4 + len).ok_or(Error::Short)?;
            if h & 0x7F == 0 && len >= 18 {
                let mut r = Bits { b: body, pos: 0 };
                info.min_block = r.bits(16)? as u32;
                info.max_block = r.bits(16)? as u32;
                r.bits(48)?;
                info.rate = r.bits(20)? as u32;
                info.channels = r.bits(3)? as u32 + 1;
                info.bits = r.bits(5)? as u32 + 1;
                info.total = r.bits(36)?;
            }
            at += 4 + len;
            if h & 0x80 != 0 {
                break;
            }
        }
        if info.rate == 0 {
            return Err(Error::Bad("FLAC without STREAMINFO"));
        }
        Ok(Reader { info, at, start: at })
    }

    /// A reader of frames given one by one (Matroska's A_FLAC, MP4's fLaC): `info` from the
    /// stream's STREAMINFO ([`Reader::open`] of the CodecPrivate's "fLaC" and blocks); each
    /// frame then [`Reader::next`] on its own bytes after [`Reader::rewind`].
    pub fn for_frames(info: Info) -> Reader {
        Reader { info, at: 0, start: 0 }
    }

    /// Back to the start of what is given next.
    pub fn rewind(&mut self) {
        self.at = 0;
        self.start = 0;
    }

    /// The next frame, or None at the end. A frame whose CRC-16 is wrong is an error; the next
    /// call looks for the frame after it.
    pub fn next(&mut self, b: &[u8]) -> Option<Result<Frame, Error>> {
        loop {
            if self.at + 2 > b.len() {
                return None;
            }
            let Some(h) = head(b, self.at, &self.info) else {
                // not a frame after all (a sync code inside the audio, or none): look further
                self.at += 1;
                continue;
            };
            let start = self.at;
            // were this frame bad, the next call starts just past its sync code
            self.at += 1;
            return Some(self.frame(b, start, h));
        }
    }

    fn frame(&mut self, b: &[u8], start: usize, h: Head) -> Result<Frame, Error> {
        let mut r = Bits { b, pos: h.body_bit };
        let n_ch = if h.chan <= 7 { h.chan + 1 } else { 2 };
        let mut chs: Vec<Vec<i64>> = Vec::with_capacity(n_ch as usize);
        for c in 0..n_ch {
            // the side channel has one bit more
            let extra = match (h.chan, c) {
                (8, 1) | (9, 0) | (10, 1) => 1,
                _ => 0,
            };
            chs.push(subframe(&mut r, h.block, h.bps + extra)?);
        }
        r.align();
        let end = r.pos / 8;
        let want = u16::from_be_bytes([*b.get(end).ok_or(Error::Short)?, *b.get(end + 1).ok_or(Error::Short)?]);
        if crc16(&b[start..end]) != want {
            return Err(Error::Bad("FLAC: a frame's CRC-16 does not match"));
        }
        match h.chan {
            8 => {
                for i in 0..h.block {
                    chs[1][i] = chs[0][i] - chs[1][i];
                }
            }
            9 => {
                for i in 0..h.block {
                    chs[0][i] += chs[1][i];
                }
            }
            10 => {
                for i in 0..h.block {
                    let (mid, side) = (chs[0][i], chs[1][i]);
                    let mid = (mid << 1) | (side & 1);
                    chs[0][i] = (mid + side) >> 1;
                    chs[1][i] = (mid - side) >> 1;
                }
            }
            _ => {}
        }
        let mut samples = Vec::with_capacity(h.block * chs.len());
        for i in 0..h.block {
            for ch in &chs {
                samples.push(ch[i] as i32);
            }
        }
        self.at = end + 2;
        Ok(Frame { first: h.first, samples })
    }

    /// The first frame at or after byte `from` (none: past the last): its place and first sample.
    fn frame_from(&self, b: &[u8], from: usize) -> Option<(usize, u64)> {
        (from.max(self.start)..b.len().saturating_sub(2)).find_map(|at| head(b, at, &self.info).map(|h| (at, h.first)))
    }

    /// Moves to the frame holding sample `sample` (per channel), found by where it should be in
    /// the file and then frame by frame; the next frame read starts there. The number of the
    /// frame's first sample, at or before `sample` (the start, for a sample before it; the last
    /// frame, for one past the end).
    pub fn seek(&mut self, b: &[u8], sample: u64) -> u64 {
        let Some((first_at, _)) = self.frame_from(b, self.start) else {
            self.at = b.len();
            return 0;
        };
        let total = self.info.total.max(1);
        let span = b.len().saturating_sub(first_at) as u64;
        // where it would be if every sample took as many bytes; a frame found past it is backed off
        let mut guess = first_at + (span as u128 * sample.min(total) as u128 / total as u128) as usize;
        let mut found = self.frame_from(b, guess).unwrap_or((first_at, 0));
        let per = (span / total).max(1) as usize * self.info.channels.max(1) as usize;
        let mut tries = 0;
        while found.1 > sample && found.0 > first_at && tries < 24 {
            let back = ((found.1 - sample) as usize).saturating_mul(per).max(8192) << tries.min(8);
            guess = guess.saturating_sub(back).max(first_at);
            found = self.frame_from(b, guess).unwrap_or((first_at, 0));
            tries += 1;
        }
        if found.1 > sample {
            found = (first_at, 0);
        }
        // then forward, frame by frame, while the next one still starts at or before it
        while let Some(next) = self.frame_from(b, found.0 + 2).filter(|n| n.1 <= sample && n.1 > found.1) {
            found = next;
        }
        self.at = found.0;
        found.1
    }
}

/// Decodes a FLAC file to its samples, channels interleaved, at the file's own bit depth.
pub fn decode(b: &[u8]) -> Result<Sound, Error> {
    let mut r = Reader::open(b)?;
    let info = r.info;
    let mut samples: Vec<i32> = Vec::with_capacity((info.total as usize).min(1 << 26) * info.channels as usize);
    while let Some(f) = r.next(b) {
        samples.extend_from_slice(&f?.samples);
    }
    Ok(Sound { rate: info.rate, channels: info.channels, bits: info.bits, samples })
}
