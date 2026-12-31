//! The PulseAudio native protocol's packets and values, written and read: shared by the asking side
//! ([`crate::pulse`]) and the answering side (phai-mixer).
//!
//! A packet is a 20-byte descriptor (five big-endian u32: length, channel, offset high, offset low,
//! flags) and its payload. A command's payload is a "tagstruct": values, each after a one-letter type.
//! The reader trusts nothing: a wrong letter, a length past the end, a string with no end or not UTF-8
//! is `None`, and nothing is made larger than what came.

/// The channel of a packet that is a command.
pub const COMMAND: u32 = 0xFFFF_FFFF;
/// Bytes of a packet's descriptor.
pub const HEAD: usize = 20;
/// The most channels a stream has (PA_CHANNELS_MAX).
pub const CHANNELS: usize = 32;

/// A tagstruct being written.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Tags(pub Vec<u8>);

impl Tags {
    pub fn command(cmd: u32, tag: u32) -> Tags {
        let mut t = Tags::default();
        t.u32(cmd).u32(tag);
        t
    }
    fn tagged(&mut self, letter: u8, b: &[u8]) -> &mut Tags {
        self.0.push(letter);
        self.0.extend_from_slice(b);
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Tags {
        self.tagged(b'L', &v.to_be_bytes())
    }
    pub fn u8(&mut self, v: u8) -> &mut Tags {
        self.tagged(b'B', &[v])
    }
    pub fn u64(&mut self, v: u64) -> &mut Tags {
        self.tagged(b'R', &v.to_be_bytes())
    }
    pub fn i64(&mut self, v: i64) -> &mut Tags {
        self.tagged(b'r', &v.to_be_bytes())
    }
    /// A length of time, in microseconds.
    pub fn usec(&mut self, v: u64) -> &mut Tags {
        self.tagged(b'U', &v.to_be_bytes())
    }
    /// A moment: seconds and microseconds.
    pub fn time(&mut self, (s, us): (u32, u32)) -> &mut Tags {
        self.tagged(b'T', &s.to_be_bytes());
        self.0.extend_from_slice(&us.to_be_bytes());
        self
    }
    pub fn bool(&mut self, v: bool) -> &mut Tags {
        self.0.push(if v { b'1' } else { b'0' });
        self
    }
    pub fn string(&mut self, s: Option<&str>) -> &mut Tags {
        match s {
            Some(s) => {
                self.0.push(b't');
                // a NUL inside would end it early: none is let in
                self.0.extend(s.bytes().filter(|b| *b != 0));
                self.0.push(0);
            }
            None => self.0.push(b'N'),
        }
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Tags {
        self.tagged(b'x', &(b.len() as u32).to_be_bytes());
        self.0.extend_from_slice(b);
        self
    }
    pub fn sample_spec(&mut self, format: u8, channels: u8, rate: u32) -> &mut Tags {
        self.tagged(b'a', &[format, channels]);
        self.0.extend_from_slice(&rate.to_be_bytes());
        self
    }
    pub fn channel_map(&mut self, map: &[u8]) -> &mut Tags {
        self.tagged(b'm', &[map.len() as u8]);
        self.0.extend_from_slice(map);
        self
    }
    pub fn volume(&mut self, vols: &[u32]) -> &mut Tags {
        self.tagged(b'v', &[vols.len() as u8]);
        for v in vols {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
        self
    }
    /// One volume, of no channel.
    pub fn volume_one(&mut self, v: u32) -> &mut Tags {
        self.tagged(b'V', &v.to_be_bytes())
    }
    /// A property list: each key, its value's length (with its NUL) and the value.
    pub fn props<K: AsRef<str>, V: AsRef<str>>(&mut self, p: &[(K, V)]) -> &mut Tags {
        self.0.push(b'P');
        for (k, v) in p {
            self.string(Some(k.as_ref()));
            let mut val: Vec<u8> = v.as_ref().bytes().filter(|b| *b != 0).collect();
            val.push(0);
            self.u32(val.len() as u32);
            self.bytes(&val);
        }
        self.0.push(b'N');
        self
    }
    /// A format: its encoding (1 is PCM) and its properties.
    pub fn format<K: AsRef<str>, V: AsRef<str>>(&mut self, encoding: u8, p: &[(K, V)]) -> &mut Tags {
        self.0.push(b'f');
        self.u8(encoding).props(p)
    }
    /// The packet: descriptor and payload.
    pub fn packet(&self) -> Vec<u8> {
        packet(COMMAND, &self.0)
    }
}

/// A packet on `channel` with `payload`.
pub fn packet(channel: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(HEAD + payload.len());
    for v in [payload.len() as u32, channel, 0, 0, 0] {
        p.extend_from_slice(&v.to_be_bytes());
    }
    p.extend_from_slice(payload);
    p
}

/// A tagstruct being read.
pub struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Reader<'a> {
        Reader { b, at: 0 }
    }
    /// What is not read yet.
    pub fn rest(&self) -> &'a [u8] {
        self.b.get(self.at..).unwrap_or(&[])
    }
    /// The next value's letter.
    pub fn letter(&self) -> Option<u8> {
        self.b.get(self.at).copied()
    }
    fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(b)
    }
    fn tagged(&mut self, letter: u8, n: usize) -> Option<&'a [u8]> {
        if self.letter()? != letter {
            return None;
        }
        let b = self.b.get(self.at + 1..(self.at + 1).checked_add(n)?)?;
        self.at += 1 + n;
        Some(b)
    }
    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.tagged(b'L', 4)?.try_into().ok()?))
    }
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.tagged(b'B', 1)?[0])
    }
    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.tagged(b'R', 8)?.try_into().ok()?))
    }
    pub fn i64(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.tagged(b'r', 8)?.try_into().ok()?))
    }
    pub fn usec(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.tagged(b'U', 8)?.try_into().ok()?))
    }
    pub fn time(&mut self) -> Option<(u32, u32)> {
        let b = self.tagged(b'T', 8)?;
        Some((u32::from_be_bytes(b[..4].try_into().ok()?), u32::from_be_bytes(b[4..].try_into().ok()?)))
    }
    pub fn bool(&mut self) -> Option<bool> {
        let v = match self.letter()? {
            b'1' => true,
            b'0' => false,
            _ => return None,
        };
        self.at += 1;
        Some(v)
    }
    /// A string, or `Some(None)` for "no string".
    pub fn string(&mut self) -> Option<Option<&'a str>> {
        if self.letter()? == b'N' {
            self.at += 1;
            return Some(None);
        }
        if self.letter()? != b't' {
            return None;
        }
        let b = self.b.get(self.at + 1..)?;
        let n = b.iter().position(|c| *c == 0)?;
        let s = std::str::from_utf8(&b[..n]).ok()?;
        self.at += n + 2;
        Some(Some(s))
    }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = u32::from_be_bytes(self.tagged(b'x', 4)?.try_into().ok()?);
        self.raw(n as usize)
    }
    /// Format, channels, rate: as they came, nothing checked.
    pub fn sample_spec(&mut self) -> Option<(u8, u8, u32)> {
        let b = self.tagged(b'a', 6)?;
        Some((b[0], b[1], u32::from_be_bytes(b[2..].try_into().ok()?)))
    }
    pub fn channel_map(&mut self) -> Option<&'a [u8]> {
        let n = self.tagged(b'm', 1)?[0] as usize;
        if n > CHANNELS {
            return None;
        }
        self.raw(n)
    }
    pub fn volume(&mut self) -> Option<Vec<u32>> {
        let n = self.tagged(b'v', 1)?[0] as usize;
        if n > CHANNELS {
            return None;
        }
        Some(self.raw(n * 4)?.chunks_exact(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect())
    }
    pub fn volume_one(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.tagged(b'V', 4)?.try_into().ok()?))
    }
    /// A property list. A value that is not text (a picture) is passed over.
    pub fn props(&mut self) -> Option<Vec<(&'a str, &'a str)>> {
        self.tagged(b'P', 0)?;
        let mut out = Vec::new();
        while let Some(key) = self.string()? {
            let n = self.u32()? as usize;
            let v = self.bytes()?;
            if v.len() != n {
                return None;
            }
            if let Some(v) = v.strip_suffix(&[0]).and_then(|v| std::str::from_utf8(v).ok()) {
                out.push((key, v));
            }
        }
        Some(out)
    }
    /// A format: its encoding and properties.
    pub fn format(&mut self) -> Option<(u8, Vec<(&'a str, &'a str)>)> {
        self.tagged(b'f', 0)?;
        Some((self.u8()?, self.props()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind of value read back as it was written, and nothing left over.
    #[test]
    fn written_and_read() {
        let mut t = Tags::default();
        t.u32(7).u8(9).u64(u64::MAX).i64(-5).usec(1_000_001).time((3, 999_999)).bool(true).bool(false).string(Some("ไผ่")).string(None);
        t.bytes(&[1, 0, 2]).sample_spec(5, 2, 48_000).channel_map(&[1, 2]).volume(&[0x10000, 3]).volume_one(8);
        t.props(&[("a", "ก"), ("b", "")]).format(1, &[("format.rate", "48000")]);
        let mut r = Reader::new(&t.0);
        assert_eq!((r.u32(), r.u8(), r.u64(), r.i64(), r.usec(), r.time()), (Some(7), Some(9), Some(u64::MAX), Some(-5), Some(1_000_001), Some((3, 999_999))));
        assert_eq!((r.bool(), r.bool(), r.string(), r.string()), (Some(true), Some(false), Some(Some("ไผ่")), Some(None)));
        assert_eq!((r.bytes(), r.sample_spec(), r.channel_map()), (Some(&[1u8, 0, 2][..]), Some((5, 2, 48_000)), Some(&[1u8, 2][..])));
        assert_eq!((r.volume(), r.volume_one()), (Some(vec![0x10000, 3]), Some(8)));
        assert_eq!(r.props(), Some(vec![("a", "ก"), ("b", "")]));
        assert_eq!(r.format(), Some((1, vec![("format.rate", "48000")])));
        assert!(r.rest().is_empty());
        // cut anywhere, no value is read past the end
        for n in 0..t.0.len() {
            let mut r = Reader::new(&t.0[..n]);
            while r.u32().is_some() || r.u8().is_some() || r.u64().is_some() || r.i64().is_some() || r.usec().is_some() || r.time().is_some() || r.bool().is_some() || r.string().is_some() || r.bytes().is_some() || r.sample_spec().is_some() || r.channel_map().is_some() || r.volume().is_some() || r.volume_one().is_some() || r.props().is_some() || r.format().is_some() {}
        }
    }

    #[test]
    fn what_is_wrong_is_refused() {
        assert_eq!(Reader::new(b"x\xff\xff\xff\xffab").bytes(), None, "longer than what came");
        assert_eq!(Reader::new(b"tabc").string(), None, "no end");
        assert_eq!(Reader::new(b"t\xff\xfe\0").string(), None, "not text");
        assert_eq!(Reader::new(b"L\0\0").u32(), None);
        assert_eq!(Reader::new(b"m\x21").channel_map(), None, "33 channels");
        assert_eq!(Reader::new(b"v\xff").volume(), None);
        assert_eq!(Reader::new(b"Pta\0L\0\0\0\x09x\0\0\0\x01\0N").props(), None, "two lengths that differ");
        // a value that is a picture: passed over, the rest read
        let mut t = Tags::default();
        t.0.push(b'P');
        t.string(Some("icon")).u32(2).bytes(&[0xFF, 0]).string(Some("k")).u32(2).bytes(b"v\0").string(None);
        assert_eq!(Reader::new(&t.0).props(), Some(vec![("k", "v")]));
    }
}
