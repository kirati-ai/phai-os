//! D-Bus values, their signatures, and how they lie in bytes ("Type System" and "Marshaling (Wire
//! Format)" in the D-Bus Specification): each value aligned to its own size (a struct and a dict
//! entry to 8), a string as its length, its bytes and a NUL, an array as its length in bytes, padding
//! to its element's alignment (there even when it is empty, and not counted), then its elements; a
//! variant as its signature, then its value.

use crate::Error;

/// One D-Bus value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    U8(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    /// An object path ("/net/connman/iwd/0/4").
    Path(String),
    /// A signature ("a{sv}").
    Sig(String),
    /// A Unix file descriptor's index into the message's descriptors.
    Fd(u32),
    /// An array: its element's signature (so an empty one still has its type) and its elements.
    Array(String, Vec<Value>),
    Struct(Vec<Value>),
    /// A dict entry: only inside an array (`a{sv}`), its key a basic type.
    Entry(Box<Value>, Box<Value>),
    Variant(Box<Value>),
}

/// The deepest a value may nest: 32 arrays and 32 structs (the specification's limits together).
pub const MAX_DEPTH: u32 = 64;
/// The longest an array may be: 64 MiB.
pub const MAX_ARRAY: usize = 64 << 20;

impl Value {
    /// The value's signature ("s", "a{sv}", "(on)").
    pub fn signature(&self) -> String {
        match self {
            Value::U8(_) => "y".into(),
            Value::Bool(_) => "b".into(),
            Value::I16(_) => "n".into(),
            Value::U16(_) => "q".into(),
            Value::I32(_) => "i".into(),
            Value::U32(_) => "u".into(),
            Value::I64(_) => "x".into(),
            Value::U64(_) => "t".into(),
            Value::F64(_) => "d".into(),
            Value::Str(_) => "s".into(),
            Value::Path(_) => "o".into(),
            Value::Sig(_) => "g".into(),
            Value::Fd(_) => "h".into(),
            Value::Array(e, _) => format!("a{e}"),
            Value::Struct(v) => format!("({})", v.iter().map(Value::signature).collect::<String>()),
            Value::Entry(k, v) => format!("{{{}{}}}", k.signature(), v.signature()),
            Value::Variant(_) => "v".into(),
        }
    }

    pub fn str(s: &str) -> Value {
        Value::Str(s.to_string())
    }

    /// `a{sv}` from pairs of a name and a value.
    pub fn dict_sv(pairs: Vec<(&str, Value)>) -> Value {
        Value::Array("{sv}".into(), pairs.into_iter().map(|(k, v)| Value::Entry(Box::new(Value::str(k)), Box::new(Value::Variant(Box::new(v))))).collect())
    }

    /// The value inside any variants.
    pub fn inner(&self) -> &Value {
        match self {
            Value::Variant(v) => v.inner(),
            v => v,
        }
    }

    /// A string, an object path or a signature.
    pub fn as_str(&self) -> Option<&str> {
        match self.inner() {
            Value::Str(s) | Value::Path(s) | Value::Sig(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self.inner() {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Any integer, as i64 (a u64 above i64's range is None).
    pub fn as_i64(&self) -> Option<i64> {
        match *self.inner() {
            Value::U8(x) => Some(x as i64),
            Value::I16(x) => Some(x as i64),
            Value::U16(x) => Some(x as i64),
            Value::I32(x) => Some(x as i64),
            Value::U32(x) => Some(x as i64),
            Value::I64(x) => Some(x),
            Value::U64(x) => i64::try_from(x).ok(),
            _ => None,
        }
    }

    /// An array's elements, or a struct's fields.
    pub fn items(&self) -> &[Value] {
        match self.inner() {
            Value::Array(_, v) | Value::Struct(v) => v,
            _ => &[],
        }
    }

    /// In a dict (an array of entries keyed by a string or a path): the value for `key`, inside
    /// its variant.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.items().iter().find_map(|e| match e {
            Value::Entry(k, v) if k.as_str() == Some(key) => Some(v.inner()),
            _ => None,
        })
    }

    /// A dict's entries as (key, value inside its variant).
    pub fn entries(&self) -> Vec<(&str, &Value)> {
        self.items()
            .iter()
            .filter_map(|e| match e {
                Value::Entry(k, v) => Some((k.as_str()?, v.inner())),
                _ => None,
            })
            .collect()
    }
}

/// How a type's values are aligned, by its signature's first character.
pub fn alignment(c: u8) -> usize {
    match c {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b's' | b'o' | b'h' | b'a' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

fn basic(c: u8) -> bool {
    b"ybnqiuxtdsogh".contains(&c)
}

/// The length of the one complete type at the start of `s`; `array`: directly inside an array
/// (where a dict entry may be).
fn one(s: &[u8], depth: u32, array: bool) -> Result<usize, Error> {
    if depth > MAX_DEPTH {
        return Err(Error::wire("signature nests too deep"));
    }
    match s.first() {
        None => Err(Error::wire("signature ends inside a type")),
        Some(&c) if basic(c) || c == b'v' => Ok(1),
        Some(b'a') => Ok(1 + one(&s[1..], depth + 1, true)?),
        Some(b'(') => {
            let mut i = 1;
            if s.get(1) == Some(&b')') {
                return Err(Error::wire("an empty struct"));
            }
            while s.get(i) != Some(&b')') {
                if i >= s.len() {
                    return Err(Error::wire("a struct not closed"));
                }
                i += one(&s[i..], depth + 1, false)?;
            }
            Ok(i + 1)
        }
        Some(b'{') if array => {
            if !s.get(1).is_some_and(|&k| basic(k)) {
                return Err(Error::wire("a dict entry's key is not a basic type"));
            }
            let v = one(&s[2..], depth + 1, false)?;
            if s.get(2 + v) != Some(&b'}') {
                return Err(Error::wire("a dict entry has more than a key and a value"));
            }
            Ok(3 + v)
        }
        Some(&c) => Err(Error::wire(format!("not a type in a signature: {:?}", c as char))),
    }
}

/// A signature cut into its complete types ("sa{sv}" into "s" and "a{sv}"); at most 255 bytes.
pub fn split(sig: &str) -> Result<Vec<&str>, Error> {
    if sig.len() > 255 {
        return Err(Error::wire("a signature longer than 255"));
    }
    let b = sig.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let n = one(&b[i..], 0, false)?;
        out.push(&sig[i..i + n]);
        i += n;
    }
    Ok(out)
}

/// An object path: "/" or "/" and elements of [A-Za-z0-9_], none empty, no "/" at the end.
pub fn valid_path(p: &str) -> bool {
    p == "/" || (p.starts_with('/') && !p.ends_with('/') && p[1..].split('/').all(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')))
}

/// Values written little-endian, aligned from the start of `buf` (a message's start, or its body's,
/// which is aligned to 8).
#[derive(Debug, Default)]
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn pad(&mut self, n: usize) {
        while self.buf.len() % n != 0 {
            self.buf.push(0);
        }
    }

    fn u32(&mut self, x: u32) {
        self.pad(4);
        self.buf.extend(x.to_le_bytes());
    }

    pub fn put(&mut self, v: &Value) {
        match v {
            Value::U8(x) => self.buf.push(*x),
            Value::Bool(b) => self.u32(*b as u32),
            Value::I16(x) => {
                self.pad(2);
                self.buf.extend(x.to_le_bytes());
            }
            Value::U16(x) => {
                self.pad(2);
                self.buf.extend(x.to_le_bytes());
            }
            Value::I32(x) => {
                self.pad(4);
                self.buf.extend(x.to_le_bytes());
            }
            Value::U32(x) | Value::Fd(x) => self.u32(*x),
            Value::I64(x) => {
                self.pad(8);
                self.buf.extend(x.to_le_bytes());
            }
            Value::U64(x) => {
                self.pad(8);
                self.buf.extend(x.to_le_bytes());
            }
            Value::F64(x) => {
                self.pad(8);
                self.buf.extend(x.to_le_bytes());
            }
            Value::Str(s) | Value::Path(s) => {
                self.u32(s.len() as u32);
                self.buf.extend(s.as_bytes());
                self.buf.push(0);
            }
            Value::Sig(s) => {
                self.buf.push(s.len() as u8);
                self.buf.extend(s.as_bytes());
                self.buf.push(0);
            }
            Value::Array(e, items) => {
                self.pad(4);
                let at = self.buf.len();
                self.buf.extend([0; 4]);
                self.pad(alignment(e.as_bytes().first().copied().unwrap_or(b'y')));
                let start = self.buf.len();
                for i in items {
                    self.put(i);
                }
                let n = (self.buf.len() - start) as u32;
                self.buf[at..at + 4].copy_from_slice(&n.to_le_bytes());
            }
            Value::Struct(fields) => {
                self.pad(8);
                for f in fields {
                    self.put(f);
                }
            }
            Value::Entry(k, v) => {
                self.pad(8);
                self.put(k);
                self.put(v);
            }
            Value::Variant(inner) => {
                self.put(&Value::Sig(inner.signature()));
                self.put(inner);
            }
        }
    }
}

/// Values read from bytes in either byte order, aligned from the start of `b`.
pub struct Reader<'a> {
    b: &'a [u8],
    pub p: usize,
    le: bool,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8], little_endian: bool) -> Reader<'a> {
        Reader { b, p: 0, le: little_endian }
    }

    /// Skip to a multiple of `n`; the padding must be zeros.
    pub fn pad(&mut self, n: usize) -> Result<(), Error> {
        let to = self.p.div_ceil(n) * n;
        if to > self.b.len() {
            return Err(Error::wire("the message ends in padding"));
        }
        if self.b[self.p..to].iter().any(|&x| x != 0) {
            return Err(Error::wire("padding that is not zero"));
        }
        self.p = to;
        Ok(())
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.b.len()).ok_or_else(|| Error::wire("the message ends inside a value"))?;
        let s = &self.b[self.p..end];
        self.p = end;
        Ok(s)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.pad(N)?;
        let mut a: [u8; N] = self.bytes(N)?.try_into().map_err(|_| Error::wire("short"))?;
        if !self.le {
            a.reverse();
        }
        Ok(a)
    }

    pub fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.fixed::<4>()?))
    }

    fn text(&mut self, n: usize) -> Result<String, Error> {
        let s = self.bytes(n)?;
        if self.bytes(1)? != [0] {
            return Err(Error::wire("a string without its NUL"));
        }
        let s = std::str::from_utf8(s).map_err(|_| Error::wire("a string that is not UTF-8"))?;
        if s.contains('\0') {
            return Err(Error::wire("a NUL inside a string"));
        }
        Ok(s.to_string())
    }

    /// One value of the complete type `sig`.
    pub fn take(&mut self, sig: &str) -> Result<Value, Error> {
        if one(sig.as_bytes(), 0, false)? != sig.len() {
            return Err(Error::wire("not one complete type"));
        }
        self.value(sig.as_bytes(), 0)
    }

    fn value(&mut self, s: &[u8], depth: u32) -> Result<Value, Error> {
        if depth > MAX_DEPTH {
            return Err(Error::wire("a value nests too deep"));
        }
        Ok(match s[0] {
            b'y' => Value::U8(self.bytes(1)?[0]),
            b'b' => match self.u32()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(Error::wire("a boolean that is not 0 or 1")),
            },
            b'n' => Value::I16(i16::from_le_bytes(self.fixed::<2>()?)),
            b'q' => Value::U16(u16::from_le_bytes(self.fixed::<2>()?)),
            b'i' => Value::I32(i32::from_le_bytes(self.fixed::<4>()?)),
            b'u' => Value::U32(self.u32()?),
            b'h' => Value::Fd(self.u32()?),
            b'x' => Value::I64(i64::from_le_bytes(self.fixed::<8>()?)),
            b't' => Value::U64(u64::from_le_bytes(self.fixed::<8>()?)),
            b'd' => Value::F64(f64::from_le_bytes(self.fixed::<8>()?)),
            b's' => {
                let n = self.u32()? as usize;
                Value::Str(self.text(n)?)
            }
            b'o' => {
                let n = self.u32()? as usize;
                let p = self.text(n)?;
                if !valid_path(&p) {
                    return Err(Error::wire("not an object path"));
                }
                Value::Path(p)
            }
            b'g' => {
                let n = self.bytes(1)?[0] as usize;
                let g = self.text(n)?;
                split(&g)?;
                Value::Sig(g)
            }
            b'a' => {
                let n = self.u32()? as usize;
                if n > MAX_ARRAY {
                    return Err(Error::wire("an array longer than 64 MiB"));
                }
                let elem = &s[1..];
                self.pad(alignment(elem[0]))?;
                let end = self.p.checked_add(n).filter(|&e| e <= self.b.len()).ok_or_else(|| Error::wire("an array longer than its message"))?;
                let mut items = vec![];
                while self.p < end {
                    items.push(self.value(elem, depth + 1)?);
                }
                if self.p != end {
                    return Err(Error::wire("an array's last element goes past its length"));
                }
                Value::Array(String::from_utf8_lossy(elem).into_owned(), items)
            }
            b'(' => {
                self.pad(8)?;
                let inner = &s[1..s.len() - 1];
                let mut fields = vec![];
                let mut i = 0;
                while i < inner.len() {
                    let k = one(&inner[i..], depth + 1, false)?;
                    fields.push(self.value(&inner[i..i + k], depth + 1)?);
                    i += k;
                }
                Value::Struct(fields)
            }
            b'{' => {
                self.pad(8)?;
                let k = self.value(&s[1..2], depth + 1)?;
                let v = self.value(&s[2..s.len() - 1], depth + 1)?;
                Value::Entry(Box::new(k), Box::new(v))
            }
            b'v' => {
                let n = self.bytes(1)?[0] as usize;
                let g = self.text(n)?;
                let parts = split(&g)?;
                if parts.len() != 1 {
                    return Err(Error::wire("a variant's signature is not one type"));
                }
                Value::Variant(Box::new(self.value(g.as_bytes(), depth + 1)?))
            }
            c => return Err(Error::wire(format!("not a type: {:?}", c as char))),
        })
    }
}
