//! Reading bits (spec 7.2, 7.4.1.1, 9.1): the RBSP taken out of a NAL unit with its emulation
//! prevention bytes removed, then u(n), ue(v), se(v), te(v) read from it, most significant first.
//! Past the end of the data the reader gives zeros and remembers that it went past; every caller
//! that loops checks `overrun` so that a cut-off slice is an error, never a hang.

use super::Error;

/// The RBSP of a NAL unit's payload (7.4.1.1): every 0x000003 has its 0x03 removed.
pub fn unescape(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len());
    let mut zeros = 0usize;
    for &b in payload {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        if b == 0 {
            zeros += 1;
        } else {
            zeros = 0;
        }
        out.push(b);
    }
    out
}

/// Bits of an RBSP, most significant first.
#[derive(Clone)]
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0, end: data.len() * 8 }
    }

    /// The bit position from the start.
    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    /// Whether more bits were read than there are.
    pub fn overrun(&self) -> bool {
        self.pos > self.end
    }

    pub fn bits_left(&self) -> isize {
        self.end as isize - self.pos as isize
    }

    /// The next 32 bits without taking them (zeros past the end).
    #[inline]
    pub fn peek32(&self) -> u32 {
        let byte = self.pos >> 3;
        let mut w = [0u8; 8];
        if byte + 8 <= self.data.len() {
            w.copy_from_slice(&self.data[byte..byte + 8]);
        } else if byte < self.data.len() {
            let n = self.data.len() - byte;
            w[..n].copy_from_slice(&self.data[byte..]);
        }
        let v = u64::from_be_bytes(w);
        ((v << (self.pos & 7)) >> 32) as u32
    }

    #[inline]
    pub fn skip(&mut self, n: usize) {
        self.pos += n;
    }

    /// u(n), n <= 32.
    #[inline]
    pub fn u(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek32() >> (32 - n);
        self.pos += n as usize;
        v
    }

    #[inline]
    pub fn flag(&mut self) -> bool {
        self.u(1) == 1
    }

    /// ue(v) (9.1): an error when the code is longer than 32 bits or runs past the end.
    #[inline]
    pub fn ue(&mut self) -> Result<u32, Error> {
        let p = self.peek32();
        let lz = p.leading_zeros();
        if lz < 16 {
            // the whole code is in the 32 bits seen
            let len = 2 * lz + 1;
            self.pos += len as usize;
            if self.pos > self.end {
                return Err(Error::Bad("h264: a code runs past the end"));
            }
            return Ok((p >> (32 - len)) - 1);
        }
        if lz >= 32 {
            return Err(Error::Bad("h264: an Exp-Golomb code too long"));
        }
        self.pos += lz as usize + 1;
        let rest = self.u(lz);
        if self.pos > self.end {
            return Err(Error::Bad("h264: a code runs past the end"));
        }
        Ok(((1u64 << lz) - 1 + rest as u64).min(u32::MAX as u64) as u32)
    }

    /// se(v) (9.1.1).
    #[inline]
    pub fn se(&mut self) -> Result<i32, Error> {
        let k = self.ue()? as i64;
        Ok(if k & 1 == 1 { ((k + 1) / 2) as i32 } else { (-(k / 2)) as i32 })
    }

    /// te(v) (9.1): one inverted bit when the range is 1, else ue(v).
    #[inline]
    pub fn te(&mut self, range: u32) -> Result<u32, Error> {
        if range == 1 {
            Ok(1 - self.u(1))
        } else {
            self.ue()
        }
    }

    pub fn byte_aligned(&self) -> bool {
        self.pos & 7 == 0
    }

    pub fn align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }

    /// more_rbsp_data() (7.2): whether anything comes before the rbsp_stop_one_bit, the last 1 of
    /// the RBSP.
    pub fn more_rbsp_data(&self) -> bool {
        if self.pos >= self.end {
            return false;
        }
        // the last 1 bit of the data is the stop bit
        let mut last = self.data.len();
        while last > 0 && self.data[last - 1] == 0 {
            last -= 1;
        }
        if last == 0 {
            return false;
        }
        let b = self.data[last - 1];
        let stop = (last - 1) * 8 + (7 - b.trailing_zeros() as usize);
        self.pos < stop
    }

    /// The byte where the reading stands (after `align`).
    pub fn byte_pos(&self) -> usize {
        self.pos >> 3
    }
}

/// A variable-length code given as strings of '0' and '1' with their values, read by tables of
/// `ROOT` bits and sub-tables after them (Tables 9-5, 9-7 to 9-10).
pub struct Vlc {
    /// (value or sub-table start, length or -(sub-table bits)); length 0: no such code.
    table: Vec<(u16, i8)>,
}

const ROOT: u32 = 8;
const SUB: u32 = 4;

impl Vlc {
    pub fn new(codes: &[(&str, u16)]) -> Vlc {
        let parsed: Vec<(u32, u32, u16)> = codes
            .iter()
            .filter(|(c, _)| !c.is_empty())
            .map(|(c, v)| {
                let bits: String = c.chars().filter(|ch| *ch == '0' || *ch == '1').collect();
                (u32::from_str_radix(&bits, 2).unwrap_or(0), bits.len() as u32, *v)
            })
            .collect();
        let mut table = Vec::new();
        build(&mut table, &parsed, 0, 0, ROOT);
        Vlc { table }
    }

    /// Reads one code; an error for bits that are no code of the table.
    #[inline]
    pub fn read(&self, r: &mut BitReader) -> Result<u16, Error> {
        let mut base = 0usize;
        let mut bits = ROOT;
        let mut p = r.peek32();
        let mut used = 0u32;
        loop {
            let idx = (p >> (32 - bits)) as usize;
            let (v, l) = self.table[base + idx];
            if l > 0 {
                r.skip((used + l as u32) as usize);
                return Ok(v);
            }
            if l == 0 {
                return Err(Error::Bad("h264: no such variable-length code"));
            }
            used += bits;
            p <<= bits;
            base = v as usize;
            bits = (-l) as u32;
        }
    }
}

/// Fills a table of `bits` bits at the end of `table` for the codes that start with `prefix`
/// (`plen` bits long); gives the table's start.
fn build(table: &mut Vec<(u16, i8)>, codes: &[(u32, u32, u16)], prefix: u32, plen: u32, bits: u32) -> usize {
    let start = table.len();
    table.resize(start + (1 << bits), (0, 0));
    let mut subs = Vec::new();
    for &(c, l, v) in codes {
        if l <= plen || (c >> (l - plen)) != prefix && plen > 0 {
            continue;
        }
        if plen > 0 && (c >> (l - plen)) != prefix {
            continue;
        }
        let rest = l - plen;
        let rc = c & ((1u32 << rest) - 1);
        if rest <= bits {
            let shift = bits - rest;
            for k in 0..(1u32 << shift) {
                table[start + ((rc << shift) | k) as usize] = (v, rest as i8);
            }
        } else {
            let top = rc >> (rest - bits);
            if !subs.contains(&top) {
                subs.push(top);
            }
        }
    }
    for top in subs {
        let p = (prefix << bits) | top;
        let sub = build(table, codes, p, plen + bits, SUB);
        table[start + top as usize] = (sub as u16, -(SUB as i8));
    }
    start
}
