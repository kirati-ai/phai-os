//! DEFLATE (RFC 1951) and gzip (RFC 1952), written from the RFCs: [`inflate`] reads every block
//! type (stored, fixed and dynamic Huffman codes), [`deflate`] writes LZ77 matches with the fixed
//! codes, [`gunzip`] / [`gzip`] add the gzip member around them (header, CRC-32, length). Updates
//! (docs/update-format.md) are gzip files; PNG and apk use the same inflate later.

#![forbid(unsafe_code)]

/// Why data could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The data ends inside a block or a member.
    Short,
    /// A block type of 3, a stored length that does not match its complement, a code that is not
    /// in its table, a distance before the start of the output, too many lengths.
    Bad(&'static str),
    /// More than the limit given: a "zip bomb" stops here.
    TooBig,
    /// gzip only: the CRC-32 or the length at the end does not match.
    Check(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Short => f.write_str("the compressed data ends too soon"),
            Error::Bad(why) => write!(f, "bad compressed data: {why}"),
            Error::TooBig => f.write_str("the data would be larger than allowed"),
            Error::Check(why) => write!(f, "gzip check failed: {why}"),
        }
    }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    bit: u32,
    bits: u32,
}

impl Bits<'_> {
    /// `n` bits, the first one read the lowest (RFC 1951 3.1.1).
    fn get(&mut self, n: u32) -> Result<u32, Error> {
        while self.bits < n {
            let b = *self.data.get(self.at).ok_or(Error::Short)?;
            self.at += 1;
            self.bit |= (b as u32) << self.bits;
            self.bits += 8;
        }
        let v = self.bit & ((1u64 << n) - 1) as u32;
        self.bit = (self.bit as u64 >> n) as u32;
        self.bits -= n;
        Ok(v)
    }

    fn to_byte(&mut self) {
        self.bit = 0;
        self.bits = 0;
    }
}

/// A canonical Huffman code (3.2.2): how many codes of each length, and the symbols in code order.
struct Huffman {
    count: [u16; 16],
    symbol: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, Error> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[l as usize] += 1;
        }
        count[0] = 0;
        // over-subscribed codes are refused; an incomplete code is allowed (one-code distances)
        let mut left: i32 = 1;
        for &c in count.iter().skip(1) {
            left <<= 1;
            left -= c as i32;
            if left < 0 {
                return Err(Error::Bad("an over-subscribed Huffman code"));
            }
        }
        let mut offs = [0u16; 16];
        for l in 1..15 {
            offs[l + 1] = offs[l] + count[l];
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbol[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        Ok(Huffman { count, symbol })
    }

    /// One symbol, read a bit at a time (codes are written from their highest bit, 3.1.1).
    fn decode(&self, b: &mut Bits) -> Result<u16, Error> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= b.get(1)? as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                return Ok(self.symbol[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(Error::Bad("a code not in its table"))
    }
}

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn fixed_lengths() -> (Vec<u8>, Vec<u8>) {
    let mut lit = vec![8u8; 288];
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    (lit, vec![5u8; 30])
}

fn codes(b: &mut Bits, out: &mut Vec<u8>, lit: &Huffman, dist: &Huffman, limit: usize) -> Result<(), Error> {
    loop {
        let sym = lit.decode(b)?;
        match sym {
            0..=255 => {
                if out.len() >= limit {
                    return Err(Error::TooBig);
                }
                out.push(sym as u8);
            }
            256 => return Ok(()),
            257..=285 => {
                let i = (sym - 257) as usize;
                let len = LEN_BASE[i] as usize + b.get(LEN_EXTRA[i] as u32)? as usize;
                let d = dist.decode(b)? as usize;
                if d >= 30 {
                    return Err(Error::Bad("a distance code over 29"));
                }
                let dist = DIST_BASE[d] as usize + b.get(DIST_EXTRA[d] as u32)? as usize;
                if dist > out.len() {
                    return Err(Error::Bad("a distance before the start"));
                }
                if out.len() + len > limit {
                    return Err(Error::TooBig);
                }
                let start = out.len() - dist;
                for k in 0..len {
                    let c = out[start + k];
                    out.push(c);
                }
            }
            _ => return Err(Error::Bad("a length code over 285")),
        }
    }
}

/// The dynamic tables of a type-2 block (3.2.7).
fn dynamic(b: &mut Bits) -> Result<(Huffman, Huffman), Error> {
    let hlit = b.get(5)? as usize + 257;
    let hdist = b.get(5)? as usize + 1;
    let hclen = b.get(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(Error::Bad("too many lengths"));
    }
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut cl = [0u8; 19];
    for &o in ORDER.iter().take(hclen) {
        cl[o] = b.get(3)? as u8;
    }
    let clh = Huffman::new(&cl)?;
    let mut lengths = Vec::with_capacity(hlit + hdist);
    while lengths.len() < hlit + hdist {
        let sym = clh.decode(b)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths.last().ok_or(Error::Bad("a repeat with nothing before it"))?;
                for _ in 0..3 + b.get(2)? {
                    lengths.push(prev);
                }
            }
            17 => lengths.extend(std::iter::repeat(0).take(3 + b.get(3)? as usize)),
            _ => lengths.extend(std::iter::repeat(0).take(11 + b.get(7)? as usize)),
        }
    }
    if lengths.len() != hlit + hdist {
        return Err(Error::Bad("lengths run past their count"));
    }
    if lengths[256] == 0 {
        return Err(Error::Bad("no end-of-block code"));
    }
    Ok((Huffman::new(&lengths[..hlit])?, Huffman::new(&lengths[hlit..])?))
}

/// Inflates raw DEFLATE data; also returns how many input bytes it used. At most `limit` bytes out.
pub fn inflate(data: &[u8], limit: usize) -> Result<(Vec<u8>, usize), Error> {
    let mut b = Bits { data, at: 0, bit: 0, bits: 0 };
    let mut out = Vec::new();
    loop {
        let last = b.get(1)? == 1;
        match b.get(2)? {
            0 => {
                b.to_byte();
                let h = b.data.get(b.at..b.at + 4).ok_or(Error::Short)?;
                let len = u16::from_le_bytes([h[0], h[1]]);
                let nlen = u16::from_le_bytes([h[2], h[3]]);
                if len != !nlen {
                    return Err(Error::Bad("a stored length and its complement differ"));
                }
                b.at += 4;
                let body = b.data.get(b.at..b.at + len as usize).ok_or(Error::Short)?;
                if out.len() + body.len() > limit {
                    return Err(Error::TooBig);
                }
                out.extend_from_slice(body);
                b.at += len as usize;
            }
            1 => {
                let (l, d) = fixed_lengths();
                codes(&mut b, &mut out, &Huffman::new(&l)?, &Huffman::new(&d)?, limit)?;
            }
            2 => {
                let (l, d) = dynamic(&mut b)?;
                codes(&mut b, &mut out, &l, &d, limit)?;
            }
            _ => return Err(Error::Bad("block type 3")),
        }
        if last {
            return Ok((out, b.at));
        }
    }
}

struct Writer {
    out: Vec<u8>,
    bit: u64,
    bits: u32,
}

impl Writer {
    fn put(&mut self, v: u32, n: u32) {
        self.bit |= (v as u64) << self.bits;
        self.bits += n;
        while self.bits >= 8 {
            self.out.push(self.bit as u8);
            self.bit >>= 8;
            self.bits -= 8;
        }
    }

    /// A Huffman code, written from its highest bit.
    fn code(&mut self, code: u32, len: u32) {
        let mut rev = 0;
        for i in 0..len {
            rev |= ((code >> i) & 1) << (len - 1 - i);
        }
        self.put(rev, len);
    }

    fn literal(&mut self, sym: u32) {
        // the fixed code of 3.2.6
        match sym {
            0..=143 => self.code(0x30 + sym, 8),
            144..=255 => self.code(0x190 + sym - 144, 9),
            256..=279 => self.code(sym - 256, 7),
            _ => self.code(0xc0 + sym - 280, 8),
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push(self.bit as u8);
        }
        self.out
    }
}

/// Deflates `data` into one block with the fixed codes (3.2.6), LZ77 matches found with a hash of
/// three bytes and chains of up to 64 earlier places in a 32 KiB window, longest match kept.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 32768;
    const HASH: usize = 1 << 15;
    let mut w = Writer { out: Vec::with_capacity(data.len() / 2 + 16), bit: 0, bits: 0 };
    w.put(1, 1); // the last block
    w.put(1, 2); // fixed codes
    let mut head = vec![usize::MAX; HASH];
    let mut prev = vec![usize::MAX; data.len()];
    let hash = |i: usize| ((data[i] as usize) << 10 ^ (data[i + 1] as usize) << 5 ^ data[i + 2] as usize) & (HASH - 1);
    let mut i = 0;
    let insert = |i: usize, head: &mut Vec<usize>, prev: &mut Vec<usize>| {
        if i + 2 < data.len() {
            let h = hash(i);
            prev[i] = head[h];
            head[h] = i;
        }
    };
    while i < data.len() {
        let (mut best_len, mut best_dist) = (0usize, 0usize);
        if i + 2 < data.len() {
            let mut cand = head[hash(i)];
            let mut chain = 0;
            while cand != usize::MAX && i - cand <= WINDOW && chain < 64 {
                let max = (data.len() - i).min(258);
                let mut l = 0;
                while l < max && data[cand + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = i - cand;
                    if l == max {
                        break;
                    }
                }
                cand = prev[cand];
                chain += 1;
            }
        }
        if best_len >= 3 {
            let li = LEN_BASE.iter().rposition(|&b| b as usize <= best_len).unwrap_or(0);
            w.literal(257 + li as u32);
            w.put((best_len - LEN_BASE[li] as usize) as u32, LEN_EXTRA[li] as u32);
            let di = DIST_BASE.iter().rposition(|&b| b as usize <= best_dist).unwrap_or(0);
            w.code(di as u32, 5);
            w.put((best_dist - DIST_BASE[di] as usize) as u32, DIST_EXTRA[di] as u32);
            for k in 0..best_len {
                insert(i + k, &mut head, &mut prev);
            }
            i += best_len;
        } else {
            w.literal(data[i] as u32);
            insert(i, &mut head, &mut prev);
            i += 1;
        }
    }
    w.literal(256);
    w.finish()
}

/// CRC-32 of ISO 3309 / ITU-T V.42, as gzip uses it (RFC 1952 8).
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// A gzip file (RFC 1952 2.3): one member, no name, the time 0 so the same data gives the same file.
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3]; // OS 3: Unix
    out.extend(deflate(data));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// Every member of a gzip file, joined (RFC 1952 2.2), at most `limit` bytes.
pub fn gunzip(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let h = data.get(at..at + 10).ok_or(Error::Short)?;
        if h[0] != 0x1f || h[1] != 0x8b {
            return Err(Error::Bad("not gzip (no 1f 8b)"));
        }
        if h[2] != 8 {
            return Err(Error::Bad("a compression method other than deflate"));
        }
        let flg = h[3];
        if flg & 0xe0 != 0 {
            return Err(Error::Bad("reserved flag bits set"));
        }
        let mut p = at + 10;
        if flg & 4 != 0 {
            let x = data.get(p..p + 2).ok_or(Error::Short)?;
            p += 2 + u16::from_le_bytes([x[0], x[1]]) as usize;
        }
        for flag in [8u8, 16] {
            if flg & flag != 0 {
                while *data.get(p).ok_or(Error::Short)? != 0 {
                    p += 1;
                }
                p += 1;
            }
        }
        if flg & 2 != 0 {
            let x = data.get(p..p + 2).ok_or(Error::Short)?;
            if u16::from_le_bytes([x[0], x[1]]) != (crc32(&data[at..p]) & 0xffff) as u16 {
                return Err(Error::Check("header CRC"));
            }
            p += 2;
        }
        let (body, used) = inflate(data.get(p..).ok_or(Error::Short)?, limit - out.len())?;
        p += used;
        let t = data.get(p..p + 8).ok_or(Error::Short)?;
        if u32::from_le_bytes([t[0], t[1], t[2], t[3]]) != crc32(&body) {
            return Err(Error::Check("CRC-32"));
        }
        if u32::from_le_bytes([t[4], t[5], t[6], t[7]]) != body.len() as u32 {
            return Err(Error::Check("length"));
        }
        out.extend(body);
        at = p + 8;
        // padding after the last member is ignored, as gzip does
        if data.len() < at + 2 || data[at] != 0x1f || data[at + 1] != 0x8b {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests;
