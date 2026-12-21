//! BSON, from its specification (bsonspec.org, version 1.1): every type a server sends read, the
//! ones a person types written; and the text a grid shows for each, as mongosh writes them
//! (`ObjectId("...")`, `ISODate("...")`, `NumberDecimal("...")`...). Decimal128's text is the
//! specification's (IEEE 754-2008's to-scientific-string).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

/// One BSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Double(f64),
    String(String),
    Doc(Doc),
    Array(Vec<Value>),
    /// Subtype and bytes; subtype 4 is a UUID.
    Binary(u8, Vec<u8>),
    Undefined,
    ObjectId([u8; 12]),
    Bool(bool),
    /// Milliseconds since 1970-01-01 UTC.
    Date(i64),
    Null,
    /// Pattern and flags.
    Regex(String, String),
    DbPointer(String, [u8; 12]),
    JavaScript(String),
    Symbol(String),
    CodeWithScope(String, Doc),
    Int32(i32),
    /// Seconds and the increment.
    Timestamp(u32, u32),
    Int64(i64),
    Decimal128([u8; 16]),
    MinKey,
    MaxKey,
}

/// A document: its fields in order.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Doc(pub Vec<(String, Value)>);

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::String(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::String(s)
    }
}

impl From<i32> for Value {
    fn from(n: i32) -> Value {
        Value::Int32(n)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::Int64(n)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<Doc> for Value {
    fn from(d: Doc) -> Value {
        Value::Doc(d)
    }
}

impl From<Vec<Value>> for Value {
    fn from(a: Vec<Value>) -> Value {
        Value::Array(a)
    }
}

impl Doc {
    pub fn new() -> Doc {
        Doc(Vec::new())
    }

    /// This document with one more field: for building commands.
    pub fn with(mut self, k: &str, v: impl Into<Value>) -> Doc {
        self.0.push((k.to_string(), v.into()));
        self
    }

    /// The field `k` set: in its place when there, else at the end.
    pub fn set(&mut self, k: &str, v: impl Into<Value>) {
        let v = v.into();
        match self.0.iter_mut().find(|(n, _)| n == k) {
            Some(f) => f.1 = v,
            None => self.0.push((k.to_string(), v)),
        }
    }

    pub fn get(&self, k: &str) -> Option<&Value> {
        self.0.iter().find(|(n, _)| n == k).map(|(_, v)| v)
    }

    pub fn remove(&mut self, k: &str) -> Option<Value> {
        let i = self.0.iter().position(|(n, _)| n == k)?;
        Some(self.0.remove(i).1)
    }

    pub fn str(&self, k: &str) -> Option<&str> {
        match self.get(k) {
            Some(Value::String(s)) => Some(s),
            _ => None,
        }
    }

    pub fn doc(&self, k: &str) -> Option<&Doc> {
        match self.get(k) {
            Some(Value::Doc(d)) => Some(d),
            _ => None,
        }
    }

    pub fn array(&self, k: &str) -> Option<&Vec<Value>> {
        match self.get(k) {
            Some(Value::Array(a)) => Some(a),
            _ => None,
        }
    }

    /// A number field, whichever of BSON's number types it came as.
    pub fn int(&self, k: &str) -> Option<i64> {
        self.get(k).and_then(Value::as_i64)
    }

    pub fn bool(&self, k: &str) -> Option<bool> {
        match self.get(k) {
            Some(Value::Bool(b)) => Some(*b),
            Some(v) => v.as_i64().map(|n| n != 0),
            None => None,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_doc(&mut out, self.0.iter().map(|(k, v)| (k.as_str(), v)));
        out
    }

    /// A whole document, its length the first four bytes say.
    pub fn decode(b: &[u8]) -> Result<Doc, String> {
        let mut r = Reader { b, at: 0 };
        let d = r.doc()?;
        Ok(d)
    }
}

impl Value {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int32(n) => Some(*n as i64),
            Value::Int64(n) => Some(*n),
            Value::Double(f) if f.is_finite() => Some(*f as i64),
            _ => None,
        }
    }

    /// MongoDB's name for the type, as `$type` takes it.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Double(_) => "double",
            Value::String(_) => "string",
            Value::Doc(_) => "object",
            Value::Array(_) => "array",
            Value::Binary(4, b) if b.len() == 16 => "uuid",
            Value::Binary(..) => "binData",
            Value::Undefined => "undefined",
            Value::ObjectId(_) => "objectId",
            Value::Bool(_) => "bool",
            Value::Date(_) => "date",
            Value::Null => "null",
            Value::Regex(..) => "regex",
            Value::DbPointer(..) => "dbPointer",
            Value::JavaScript(_) => "javascript",
            Value::Symbol(_) => "symbol",
            Value::CodeWithScope(..) => "javascriptWithScope",
            Value::Int32(_) => "int",
            Value::Timestamp(..) => "timestamp",
            Value::Int64(_) => "long",
            Value::Decimal128(_) => "decimal",
            Value::MinKey => "minKey",
            Value::MaxKey => "maxKey",
        }
    }
}

fn cstring(out: &mut Vec<u8>, s: &str) {
    // A C string ends at its first NUL; the parser refuses names with one, so none is cut here.
    out.extend(s.bytes().filter(|b| *b != 0));
    out.push(0);
}

fn string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as i32 + 1).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

fn write_doc<'a>(out: &mut Vec<u8>, fields: impl Iterator<Item = (&'a str, &'a Value)>) {
    let start = out.len();
    out.extend_from_slice(&[0, 0, 0, 0]);
    for (k, v) in fields {
        write_element(out, k, v);
    }
    out.push(0);
    let len = (out.len() - start) as i32;
    out[start..start + 4].copy_from_slice(&len.to_le_bytes());
}

fn write_element(out: &mut Vec<u8>, k: &str, v: &Value) {
    let t: u8 = match v {
        Value::Double(_) => 0x01,
        Value::String(_) => 0x02,
        Value::Doc(_) => 0x03,
        Value::Array(_) => 0x04,
        Value::Binary(..) => 0x05,
        Value::Undefined => 0x06,
        Value::ObjectId(_) => 0x07,
        Value::Bool(_) => 0x08,
        Value::Date(_) => 0x09,
        Value::Null => 0x0A,
        Value::Regex(..) => 0x0B,
        Value::DbPointer(..) => 0x0C,
        Value::JavaScript(_) => 0x0D,
        Value::Symbol(_) => 0x0E,
        Value::CodeWithScope(..) => 0x0F,
        Value::Int32(_) => 0x10,
        Value::Timestamp(..) => 0x11,
        Value::Int64(_) => 0x12,
        Value::Decimal128(_) => 0x13,
        Value::MinKey => 0xFF,
        Value::MaxKey => 0x7F,
    };
    out.push(t);
    cstring(out, k);
    match v {
        Value::Double(f) => out.extend_from_slice(&f.to_le_bytes()),
        Value::String(s) | Value::JavaScript(s) | Value::Symbol(s) => string(out, s),
        Value::Doc(d) => write_doc(out, d.0.iter().map(|(k, v)| (k.as_str(), v))),
        Value::Array(a) => {
            let keys: Vec<String> = (0..a.len()).map(|i| i.to_string()).collect();
            write_doc(out, keys.iter().map(String::as_str).zip(a.iter()));
        }
        Value::Binary(sub, b) => {
            if *sub == 2 {
                // The old binary subtype: its bytes once more with their length inside.
                out.extend_from_slice(&(b.len() as i32 + 4).to_le_bytes());
                out.push(2);
                out.extend_from_slice(&(b.len() as i32).to_le_bytes());
            } else {
                out.extend_from_slice(&(b.len() as i32).to_le_bytes());
                out.push(*sub);
            }
            out.extend_from_slice(b);
        }
        Value::Undefined | Value::Null | Value::MinKey | Value::MaxKey => {}
        Value::ObjectId(id) => out.extend_from_slice(id),
        Value::Bool(b) => out.push(*b as u8),
        Value::Date(ms) => out.extend_from_slice(&ms.to_le_bytes()),
        Value::Regex(p, f) => {
            cstring(out, p);
            // The flags in alphabetical order, as the specification asks.
            let mut flags: Vec<char> = f.chars().collect();
            flags.sort_unstable();
            flags.dedup();
            cstring(out, &flags.into_iter().collect::<String>());
        }
        Value::DbPointer(ns, id) => {
            string(out, ns);
            out.extend_from_slice(id);
        }
        Value::CodeWithScope(code, scope) => {
            let start = out.len();
            out.extend_from_slice(&[0, 0, 0, 0]);
            string(out, code);
            write_doc(out, scope.0.iter().map(|(k, v)| (k.as_str(), v)));
            let len = (out.len() - start) as i32;
            out[start..start + 4].copy_from_slice(&len.to_le_bytes());
        }
        Value::Int32(n) => out.extend_from_slice(&n.to_le_bytes()),
        Value::Timestamp(t, i) => {
            out.extend_from_slice(&i.to_le_bytes());
            out.extend_from_slice(&t.to_le_bytes());
        }
        Value::Int64(n) => out.extend_from_slice(&n.to_le_bytes()),
        Value::Decimal128(d) => out.extend_from_slice(d),
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

const SHORT: &str = "a BSON document is cut short";

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.b.len()).ok_or(SHORT)?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }

    fn i32(&mut self) -> Result<i32, String> {
        let s = self.take(4)?;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(self.i32()? as u32)
    }

    fn i64(&mut self) -> Result<i64, String> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Ok(i64::from_le_bytes(a))
    }

    fn cstring(&mut self) -> Result<String, String> {
        let rest = &self.b[self.at..];
        let n = rest.iter().position(|c| *c == 0).ok_or(SHORT)?;
        let s = String::from_utf8_lossy(&rest[..n]).to_string();
        self.at += n + 1;
        Ok(s)
    }

    fn string(&mut self) -> Result<String, String> {
        let n = self.i32()?;
        if n < 1 {
            return Err("a BSON string with a wrong length".into());
        }
        let s = self.take(n as usize)?;
        Ok(String::from_utf8_lossy(&s[..s.len() - 1]).to_string())
    }

    fn oid(&mut self) -> Result<[u8; 12], String> {
        let mut id = [0u8; 12];
        id.copy_from_slice(self.take(12)?);
        Ok(id)
    }

    fn doc(&mut self) -> Result<Doc, String> {
        let start = self.at;
        let len = self.i32()?;
        if len < 5 || start + len as usize > self.b.len() {
            return Err(SHORT.into());
        }
        let end = start + len as usize;
        let mut d = Doc::new();
        while self.at < end - 1 {
            let t = self.take(1)?[0];
            let k = self.cstring()?;
            let v = self.value(t)?;
            d.0.push((k, v));
        }
        if self.at != end - 1 || self.b[self.at] != 0 {
            return Err("a BSON document's length does not fit its fields".into());
        }
        self.at = end;
        Ok(d)
    }

    fn value(&mut self, t: u8) -> Result<Value, String> {
        Ok(match t {
            0x01 => Value::Double(f64::from_bits(self.i64()? as u64)),
            0x02 => Value::String(self.string()?),
            0x03 => Value::Doc(self.doc()?),
            0x04 => Value::Array(self.doc()?.0.into_iter().map(|(_, v)| v).collect()),
            0x05 => {
                let n = self.i32()?;
                if n < 0 {
                    return Err("a BSON binary with a wrong length".into());
                }
                let sub = self.take(1)?[0];
                let mut bytes = self.take(n as usize)?.to_vec();
                if sub == 2 && bytes.len() >= 4 {
                    bytes.drain(..4);
                }
                Value::Binary(sub, bytes)
            }
            0x06 => Value::Undefined,
            0x07 => Value::ObjectId(self.oid()?),
            0x08 => Value::Bool(self.take(1)?[0] != 0),
            0x09 => Value::Date(self.i64()?),
            0x0A => Value::Null,
            0x0B => {
                let p = self.cstring()?;
                Value::Regex(p, self.cstring()?)
            }
            0x0C => {
                let ns = self.string()?;
                Value::DbPointer(ns, self.oid()?)
            }
            0x0D => Value::JavaScript(self.string()?),
            0x0E => Value::Symbol(self.string()?),
            0x0F => {
                self.i32()?;
                let code = self.string()?;
                Value::CodeWithScope(code, self.doc()?)
            }
            0x10 => Value::Int32(self.i32()?),
            0x11 => {
                let i = self.u32()?;
                Value::Timestamp(self.u32()?, i)
            }
            0x12 => Value::Int64(self.i64()?),
            0x13 => {
                let mut d = [0u8; 16];
                d.copy_from_slice(self.take(16)?);
                Value::Decimal128(d)
            }
            0xFF => Value::MinKey,
            0x7F => Value::MaxKey,
            t => return Err(format!("a BSON type Phai does not know (0x{t:02X})")),
        })
    }
}

// ---- Text, as a grid and mongosh show it ----

/// A value's text in a grid cell: strings and numbers plain, `None` for null (and undefined),
/// the rest as [`shell`] writes them.
pub fn cell(v: &Value) -> Option<String> {
    Some(match v {
        Value::Null | Value::Undefined => return None,
        Value::String(s) | Value::Symbol(s) => s.clone(),
        Value::Int32(n) => n.to_string(),
        Value::Int64(n) => n.to_string(),
        Value::Double(f) => double(*f),
        Value::Decimal128(d) => decimal_text(d),
        Value::Bool(b) => b.to_string(),
        other => {
            let mut s = String::new();
            shell(other, &mut s);
            s
        }
    })
}

/// A document as compact relaxed JSON with mongosh's words for BSON's own types.
pub fn doc_text(d: &Doc) -> String {
    let mut s = String::new();
    shell(&Value::Doc(d.clone()), &mut s);
    s
}

/// A double as a number: plain, `1e+300` past 21 digits, `NaN`, `Infinity`.
pub fn double(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else if f != 0.0 && (f.abs() >= 1e21 || f.abs() < 1e-6) {
        format!("{f:e}")
    } else {
        format!("{f}")
    }
}

fn json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// A value as mongosh writes it, compact: `{"a":1,"b":[ObjectId("..."),ISODate("...")]}`.
pub fn shell(v: &Value, out: &mut String) {
    match v {
        Value::Double(f) => out.push_str(&double(*f)),
        Value::String(s) | Value::Symbol(s) => json_string(s, out),
        Value::Doc(d) => {
            out.push('{');
            for (i, (k, v)) in d.0.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json_string(k, out);
                out.push(':');
                shell(v, out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                shell(v, out);
            }
            out.push(']');
        }
        Value::Binary(4, b) if b.len() == 16 => out.push_str(&format!("UUID(\"{}\")", uuid_text(b))),
        Value::Binary(0, b) => out.push_str(&format!("0x{}", hex(b))),
        Value::Binary(sub, b) => out.push_str(&format!("BinData({sub},0x{})", hex(b))),
        Value::Undefined => out.push_str("undefined"),
        Value::ObjectId(id) => out.push_str(&format!("ObjectId(\"{}\")", hex(id))),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Date(ms) => match iso_date(*ms) {
            Some(s) => out.push_str(&format!("ISODate(\"{s}\")")),
            None => out.push_str(&format!("new Date({ms})")),
        },
        Value::Null => out.push_str("null"),
        Value::Regex(p, f) => {
            out.push('/');
            let mut escaped = false;
            for c in p.chars() {
                if c == '/' && !escaped {
                    out.push('\\');
                }
                escaped = c == '\\' && !escaped;
                out.push(c);
            }
            out.push('/');
            out.push_str(f);
        }
        Value::DbPointer(ns, id) => {
            out.push_str("DBPointer(");
            json_string(ns, out);
            out.push_str(&format!(",ObjectId(\"{}\"))", hex(id)));
        }
        Value::JavaScript(c) => {
            out.push_str("Code(");
            json_string(c, out);
            out.push(')');
        }
        Value::CodeWithScope(c, s) => {
            out.push_str("Code(");
            json_string(c, out);
            out.push(',');
            shell(&Value::Doc(s.clone()), out);
            out.push(')');
        }
        Value::Int32(n) => out.push_str(&n.to_string()),
        Value::Int64(n) => out.push_str(&n.to_string()),
        Value::Timestamp(t, i) => out.push_str(&format!("Timestamp({t},{i})")),
        Value::Decimal128(d) => out.push_str(&format!("NumberDecimal(\"{}\")", decimal_text(d))),
        Value::MinKey => out.push_str("MinKey()"),
        Value::MaxKey => out.push_str("MaxKey()"),
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

pub fn uuid_text(b: &[u8]) -> String {
    let h = hex(b);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// `UUID("...")`'s 16 bytes, dashes or none.
pub fn uuid_bytes(s: &str) -> Option<Vec<u8>> {
    let h: String = s.chars().filter(|c| *c != '-').collect();
    unhex(&h).filter(|b| b.len() == 16)
}

pub fn oid_parse(s: &str) -> Option<[u8; 12]> {
    let b = unhex(s)?;
    let mut id = [0u8; 12];
    if b.len() != 12 {
        return None;
    }
    id.copy_from_slice(&b);
    Some(id)
}

/// A new ObjectId: the time in seconds, five random bytes of this process, a counter.
pub fn new_oid() -> [u8; 12] {
    static RANDOM: OnceLock<[u8; 5]> = OnceLock::new();
    static COUNTER: OnceLock<AtomicU32> = OnceLock::new();
    let r = RANDOM.get_or_init(rand::random);
    let n = COUNTER.get_or_init(|| AtomicU32::new(rand::random::<u32>() & 0xFF_FFFF)).fetch_add(1, Ordering::Relaxed);
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0);
    let mut id = [0u8; 12];
    id[..4].copy_from_slice(&secs.to_be_bytes());
    id[4..9].copy_from_slice(r);
    id[9..].copy_from_slice(&n.to_be_bytes()[1..]);
    id
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ---- Dates: the proleptic Gregorian calendar, in UTC ----

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2024-01-02T03:04:05.678Z`, for years 0 to 9999.
pub fn iso_date(ms: i64) -> Option<String> {
    let days = ms.div_euclid(86_400_000);
    let rest = ms.rem_euclid(86_400_000);
    let (y, m, d) = civil(days);
    if !(0..=9999).contains(&y) {
        return None;
    }
    let (h, mi, s, f) = (rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000);
    Some(format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{f:03}Z"))
}

/// An ISO 8601 date as people write it: `2024-01-02`, `2024-01-02T03:04`, `...:05.678Z`,
/// `...+07:00`; UTC when no zone is given.
pub fn parse_iso(s: &str) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        let t = s.get(from..from + len)?;
        t.bytes().all(|c| c.is_ascii_digit()).then(|| t.parse().ok()).flatten()
    };
    let y = num(0, 4)?;
    if b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') {
        return None;
    }
    let (m, d) = (num(5, 2)? as u32, num(8, 2)? as u32);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut ms = days_from(y, m, d) * 86_400_000;
    let mut at = 10;
    if matches!(b.get(at), Some(b'T') | Some(b't') | Some(b' ')) && b.len() > at + 1 {
        let (h, mi) = (num(at + 1, 2)?, num(at + 4, 2)?);
        if b.get(at + 3) != Some(&b':') || h > 23 || mi > 59 {
            return None;
        }
        ms += h * 3_600_000 + mi * 60_000;
        at += 6;
        if b.get(at) == Some(&b':') {
            let sec = num(at + 1, 2)?;
            if sec > 60 {
                return None;
            }
            ms += sec * 1000;
            at += 3;
            if b.get(at) == Some(&b'.') {
                at += 1;
                let start = at;
                while b.get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1;
                }
                let frac = &s[start..at];
                if frac.is_empty() {
                    return None;
                }
                let first3: String = frac.chars().chain("000".chars()).take(3).collect();
                ms += first3.parse::<i64>().ok()?;
            }
        }
        match b.get(at) {
            None => {}
            Some(b'Z') | Some(b'z') => at += 1,
            Some(c @ (b'+' | b'-')) => {
                let sign = if *c == b'+' { 1 } else { -1 };
                let oh = num(at + 1, 2)?;
                let om = if b.get(at + 3) == Some(&b':') {
                    at += 1;
                    num(at + 3, 2)?
                } else {
                    num(at + 3, 2).unwrap_or(0)
                };
                at += if s.len() >= at + 5 { 5 } else { 3 };
                ms -= sign * (oh * 3_600_000 + om * 60_000);
            }
            _ => return None,
        }
    }
    (at == s.len()).then_some(ms)
}

// ---- Decimal128 (IEEE 754-2008, binary integer decimal), as the BSON specification reads it ----

const DEC_BIAS: i32 = 6176;
const DEC_MAX: u128 = 9_999_999_999_999_999_999_999_999_999_999_999;

/// The specification's text for a Decimal128: `1.5`, `-0`, `1E+3`, `1.23E-10`, `NaN`, `-Infinity`.
pub fn decimal_text(b: &[u8; 16]) -> String {
    let mut lo = [0u8; 8];
    let mut hi = [0u8; 8];
    lo.copy_from_slice(&b[..8]);
    hi.copy_from_slice(&b[8..]);
    let (lo, hi) = (u64::from_le_bytes(lo), u64::from_le_bytes(hi));
    let sign = if hi >> 63 == 1 { "-" } else { "" };
    let comb = (hi >> 58) & 0x1F;
    if comb == 0x1F {
        return "NaN".into();
    }
    if comb == 0x1E {
        return format!("{sign}Infinity");
    }
    let (exp, coeff) = if (hi >> 61) & 3 == 3 {
        // A coefficient this form makes is past 10^34: not canonical, read as zero.
        (((hi >> 47) & 0x3FFF) as i32, 0u128)
    } else {
        (((hi >> 49) & 0x3FFF) as i32, ((u128::from(hi & 0x1_FFFF_FFFF_FFFF)) << 64) | u128::from(lo))
    };
    let coeff = if coeff > DEC_MAX { 0 } else { coeff };
    let e = exp - DEC_BIAS;
    let digits = coeff.to_string();
    let n = digits.len() as i32;
    let adjusted = e + n - 1;
    let mut s = String::from(sign);
    if e <= 0 && adjusted >= -6 {
        if e == 0 {
            s.push_str(&digits);
        } else {
            let point = n + e;
            if point > 0 {
                s.push_str(&digits[..point as usize]);
                s.push('.');
                s.push_str(&digits[point as usize..]);
            } else {
                s.push_str("0.");
                s.push_str(&"0".repeat((-point) as usize));
                s.push_str(&digits);
            }
        }
    } else {
        s.push_str(&digits[..1]);
        if n > 1 {
            s.push('.');
            s.push_str(&digits[1..]);
        }
        s.push_str(&format!("E{}{}", if adjusted >= 0 { "+" } else { "-" }, adjusted.abs()));
    }
    s
}

/// A Decimal128 from its text; `None` when it is not a number or needs rounding to fit.
pub fn decimal_parse(text: &str) -> Option<[u8; 16]> {
    let t = text.trim();
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let sign: u64 = if neg { 1 << 63 } else { 0 };
    let special = |hi: u64| -> [u8; 16] {
        let mut out = [0u8; 16];
        out[8..].copy_from_slice(&(hi | sign).to_le_bytes());
        out
    };
    let lower = body.to_ascii_lowercase();
    if lower == "infinity" || lower == "inf" {
        return Some(special(0x7800_0000_0000_0000));
    }
    if lower == "nan" {
        return Some(special(0x7C00_0000_0000_0000));
    }
    let (mant, exp_text) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let mut exp: i64 = match exp_text {
        Some(x) => x.parse().ok()?,
        None => 0,
    };
    let (int_part, frac_part) = match mant.find('.') {
        Some(i) => (&mant[..i], &mant[i + 1..]),
        None => (mant, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() || !int_part.bytes().chain(frac_part.bytes()).all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut digits: String = format!("{int_part}{frac_part}").trim_start_matches('0').to_string();
    exp -= frac_part.len() as i64;
    if digits.is_empty() {
        digits.push('0');
    }
    while digits.len() > 34 && digits.ends_with('0') {
        digits.pop();
        exp += 1;
    }
    if digits.len() > 34 {
        return None;
    }
    let mut coeff: u128 = digits.parse().ok()?;
    let max_exp: i64 = 6111;
    let min_exp = -(DEC_BIAS as i64);
    while exp > max_exp && coeff != 0 && coeff * 10 <= DEC_MAX {
        coeff *= 10;
        exp -= 1;
    }
    if exp > max_exp {
        if coeff != 0 {
            return None;
        }
        exp = max_exp;
    }
    while exp < min_exp {
        if coeff == 0 {
            exp = min_exp;
        } else if coeff.is_multiple_of(10) {
            coeff /= 10;
            exp += 1;
        } else {
            return None;
        }
    }
    let biased = (exp + DEC_BIAS as i64) as u64;
    let hi = sign | (biased << 49) | (coeff >> 64) as u64;
    let lo = coeff as u64;
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&lo.to_le_bytes());
    out[8..].copy_from_slice(&hi.to_le_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_type() -> Doc {
        let mut scope = Doc::new();
        scope.set("x", 1);
        Doc::new()
            .with("double", Value::Double(1.5))
            .with("string", "ไผ่สีสุก")
            .with("doc", Doc::new().with("a", 1).with("b", Value::Array(vec![Value::Null, Value::Bool(true)])))
            .with("array", vec![Value::Int32(1), Value::String("two".into())])
            .with("binary", Value::Binary(0, vec![1, 2, 255]))
            .with("old_binary", Value::Binary(2, vec![9, 8]))
            .with("uuid", Value::Binary(4, uuid_bytes("00112233-4455-6677-8899-aabbccddeeff").unwrap()))
            .with("undefined", Value::Undefined)
            .with("oid", Value::ObjectId(oid_parse("507f1f77bcf86cd799439011").unwrap()))
            .with("bool", false)
            .with("date", Value::Date(1_700_000_000_123))
            .with("null", Value::Null)
            .with("regex", Value::Regex("^a/b".into(), "i".into()))
            .with("dbpointer", Value::DbPointer("db.c".into(), [1; 12]))
            .with("js", Value::JavaScript("function(){}".into()))
            .with("symbol", Value::Symbol("s".into()))
            .with("cws", Value::CodeWithScope("x".into(), scope))
            .with("int32", Value::Int32(-7))
            .with("timestamp", Value::Timestamp(1_700_000_000, 3))
            .with("int64", Value::Int64(1 << 40))
            .with("decimal", Value::Decimal128(decimal_parse("1.23").unwrap()))
            .with("min", Value::MinKey)
            .with("max", Value::MaxKey)
    }

    #[test]
    fn every_type_round_trips() {
        let d = every_type();
        let b = d.encode();
        assert_eq!(Doc::decode(&b).unwrap(), d);
        // A known encoding: {"hello": "world"} from bsonspec.org.
        let hello = Doc::new().with("hello", "world").encode();
        assert_eq!(hello, b"\x16\x00\x00\x00\x02hello\x00\x06\x00\x00\x00world\x00\x00");
        // Cut short, or a length that lies: an error, never a panic.
        for n in 0..b.len() {
            assert!(Doc::decode(&b[..n]).is_err());
        }
    }

    #[test]
    fn cells_read_as_mongosh_writes() {
        let d = every_type();
        let text = |k: &str| cell(d.get(k).unwrap());
        assert_eq!(text("string").as_deref(), Some("ไผ่สีสุก"));
        assert_eq!(text("double").as_deref(), Some("1.5"));
        assert_eq!(text("int64").as_deref(), Some("1099511627776"));
        assert_eq!(text("null"), None);
        assert_eq!(text("oid").as_deref(), Some("ObjectId(\"507f1f77bcf86cd799439011\")"));
        assert_eq!(text("date").as_deref(), Some("ISODate(\"2023-11-14T22:13:20.123Z\")"));
        assert_eq!(text("uuid").as_deref(), Some("UUID(\"00112233-4455-6677-8899-aabbccddeeff\")"));
        assert_eq!(text("binary").as_deref(), Some("0x0102ff"));
        assert_eq!(text("regex").as_deref(), Some("/^a\\/b/i"));
        assert_eq!(text("decimal").as_deref(), Some("1.23"));
        assert_eq!(text("doc").as_deref(), Some("{\"a\":1,\"b\":[null,true]}"));
        assert_eq!(text("timestamp").as_deref(), Some("Timestamp(1700000000,3)"));
        assert_eq!(text("min").as_deref(), Some("MinKey()"));
        assert_eq!(double(1e300), "1e300");
        assert_eq!(double(3.0), "3");
    }

    #[test]
    fn dates() {
        assert_eq!(iso_date(0).unwrap(), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_date(-1).unwrap(), "1969-12-31T23:59:59.999Z");
        assert_eq!(iso_date(951_782_400_000).unwrap(), "2000-02-29T00:00:00.000Z");
        assert_eq!(parse_iso("2000-02-29"), Some(951_782_400_000));
        assert_eq!(parse_iso("2023-11-14T22:13:20.123Z"), Some(1_700_000_000_123));
        assert_eq!(parse_iso("2023-11-15T05:13:20.123+07:00"), Some(1_700_000_000_123));
        assert_eq!(parse_iso("2023-11-15T05:13:20.123+0700"), Some(1_700_000_000_123));
        assert_eq!(parse_iso("2023-11-14T22:13"), Some(1_699_999_980_000));
        assert_eq!(parse_iso("2023-13-01"), None);
        assert_eq!(parse_iso("yesterday"), None);
        for ms in [-62_167_219_200_000i64, 0, 1, 253_402_300_799_999, 1_700_000_000_123] {
            assert_eq!(parse_iso(&iso_date(ms).unwrap()), Some(ms));
        }
    }

    #[test]
    fn decimal128_as_the_specification_writes_it() {
        // Texts from the BSON corpus' decimal128 tests: parsed, written back the same.
        for s in ["0", "-0", "1", "-1", "0.1", "0.001234", "123456789012", "1.5", "0.0", "1E+3", "1.000000000000000000000000000000000E+6144", "1E-6176", "-1.00E-8", "9.999999999999999999999999999999999E+6144", "NaN", "Infinity", "-Infinity", "0.000001", "1E-7", "12345678901234567890123456789012.34"] {
            let d = decimal_parse(s).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(decimal_text(&d), s);
        }
        // Known bytes: 1 is 0x3040 0000 0000 0000 0000 0000 0000 0001.
        let one = decimal_parse("1").unwrap();
        assert_eq!(hex(&one), "01000000000000000000000000004030");
        assert_eq!(decimal_text(&decimal_parse("1000").unwrap()), "1000");
        assert_eq!(decimal_text(&decimal_parse("1e3").unwrap()), "1E+3");
        assert_eq!(decimal_text(&decimal_parse(".5").unwrap()), "0.5");
        assert!(decimal_parse("1.2.3").is_none());
        assert!(decimal_parse("12345678901234567890123456789012345").is_none());
    }

    #[test]
    fn object_ids_are_new_each_time() {
        let (a, b) = (new_oid(), new_oid());
        assert_ne!(a, b);
        assert_eq!(a[4..9], b[4..9]);
    }
}
