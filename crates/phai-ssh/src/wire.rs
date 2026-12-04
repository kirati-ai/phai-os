//! SSH's data types (RFC 4251 5): byte, boolean, uint32, uint64, string, mpint, name-list.

#[derive(Debug, Clone, PartialEq)]
pub struct Short;

/// Reads a message from the front.
pub struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Reader<'a> {
        Reader { b, at: 0 }
    }

    pub fn left(&self) -> usize {
        self.b.len() - self.at
    }

    pub fn rest(&mut self) -> &'a [u8] {
        let r = &self.b[self.at..];
        self.at = self.b.len();
        r
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], Short> {
        let end = self.at.checked_add(n).ok_or(Short)?;
        let r = self.b.get(self.at..end).ok_or(Short)?;
        self.at = end;
        Ok(r)
    }

    pub fn byte(&mut self) -> Result<u8, Short> {
        Ok(self.bytes(1)?[0])
    }

    pub fn boolean(&mut self) -> Result<bool, Short> {
        Ok(self.byte()? != 0)
    }

    pub fn u32(&mut self) -> Result<u32, Short> {
        Ok(u32::from_be_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    pub fn u64(&mut self) -> Result<u64, Short> {
        Ok(u64::from_be_bytes(self.bytes(8)?.try_into().unwrap()))
    }

    pub fn string(&mut self) -> Result<&'a [u8], Short> {
        let n = self.u32()? as usize;
        self.bytes(n)
    }

    pub fn text(&mut self) -> Result<String, Short> {
        Ok(String::from_utf8_lossy(self.string()?).into_owned())
    }

    pub fn name_list(&mut self) -> Result<Vec<String>, Short> {
        let s = self.text()?;
        Ok(if s.is_empty() { Vec::new() } else { s.split(',').map(str::to_string).collect() })
    }
}

/// Builds a message.
#[derive(Default, Clone)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn new(kind: u8) -> Writer {
        Writer(vec![kind])
    }
    pub fn byte(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn boolean(&mut self, v: bool) -> &mut Self {
        self.byte(v as u8)
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn u64(&mut self, v: u64) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn string(&mut self, v: &[u8]) -> &mut Self {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
        self
    }
    pub fn text(&mut self, v: &str) -> &mut Self {
        self.string(v.as_bytes())
    }
    pub fn name_list(&mut self, v: &[&str]) -> &mut Self {
        self.text(&v.join(","))
    }
    /// An unsigned big-endian number as an mpint: leading zeros dropped, a zero byte put in
    /// front when the top bit is set (it would read as negative).
    pub fn mpint(&mut self, be: &[u8]) -> &mut Self {
        let mut v = be;
        while let [0, rest @ ..] = v {
            v = rest;
        }
        if v.first().is_some_and(|b| b & 0x80 != 0) {
            self.u32(v.len() as u32 + 1);
            self.0.push(0);
            self.0.extend_from_slice(v);
        } else {
            self.string(v);
        }
        self
    }
    pub fn raw(&mut self, v: &[u8]) -> &mut Self {
        self.0.extend_from_slice(v);
        self
    }
}
