//! PHP's `serialize` and `unserialize`, written from PHP's documentation of the format, and the
//! "php" session handler's `key|value` (sessions kept as PHP keeps them, phs_blueprint พ4 ก4.3).
//!
//! `N;` `b:1;` `i:5;` `d:0.5;` `s:3:"abc";` (the length in bytes) `a:2:{key;value...}`
//! `O:5:"Class":1:{s:4:"name";value}`. What if: bytes that are not UTF-8 (kept as bytes), a length
//! that runs past the end, nesting deep enough to overflow the stack (refused past 512 levels, as
//! a value that deep is not a value one keeps), a class the site does not have (PHP's
//! `__PHP_Incomplete_Class` becomes an array here: its properties kept, read as an array), `R:`/`r:`
//! references (refused: false), a closure (PHP throws; so does this).

use super::prelude::*;
use super::rt;

const DEEPEST: usize = 512;

/// `serialize($value)`.
pub fn serialize(a: &[Value]) -> R {
    let mut out = Vec::new();
    write(a.first().unwrap_or(&NULL), &mut out)?;
    Ok(Value::from_bytes(out))
}

fn write_str(b: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(format!("s:{}:\"", b.len()).as_bytes());
    out.extend_from_slice(b);
    out.extend_from_slice(b"\";");
}

/// One value written onto `out`.
pub fn write(v: &Value, out: &mut Vec<u8>) -> Result<(), Throw> {
    match v {
        Value::Null => out.extend_from_slice(b"N;"),
        Value::Bool(b) => out.extend_from_slice(if *b { b"b:1;" } else { b"b:0;" }),
        Value::Int(i) => out.extend_from_slice(format!("i:{i};").as_bytes()),
        Value::Float(f) => {
            let t = if f.is_nan() {
                "NAN".to_string()
            } else if f.is_infinite() {
                if *f > 0.0 { "INF" } else { "-INF" }.to_string()
            } else {
                // as var_export, without its ".0" on a whole number (`d:3;`, `d:-0;`; `d:1.0E+100;` keeps it)
                let t = super::text::float_repr(*f);
                match t.strip_suffix(".0") {
                    Some(w) if !t.contains('E') => w.to_string(),
                    _ => t,
                }
            };
            out.extend_from_slice(format!("d:{t};").as_bytes());
        }
        Value::Str(_) | Value::Bytes(_) => write_str(&v.bytes(), out),
        Value::Array(arr) => {
            out.extend_from_slice(format!("a:{}:{{", arr.len()).as_bytes());
            for (k, x) in arr.iter() {
                write_key(k, out);
                write(x, out)?;
            }
            out.push(b'}');
        }
        Value::Obj(o) => {
            let name = o.class.name;
            let props = o.to_array();
            out.extend_from_slice(format!("O:{}:\"{name}\":{}:{{", name.len(), props.len()).as_bytes());
            for (k, x) in props.iter() {
                write_key(k, out);
                write(x, out)?;
            }
            out.push(b'}');
        }
        Value::Func(_) => return Err(rt::error("Exception", "Serialization of 'Closure' is not allowed")),
    }
    Ok(())
}

fn write_key(k: &Key, out: &mut Vec<u8>) {
    match k {
        Key::Int(i) => out.extend_from_slice(format!("i:{i};").as_bytes()),
        Key::Str(s) => write_str(s.as_bytes(), out),
    }
}

/// `unserialize($data)`: false when it is not one whole value.
pub fn unserialize(a: &[Value]) -> Value {
    let b = a.first().map(|v| v.bytes().into_owned()).unwrap_or_default();
    let mut r = Reader { b: &b, at: 0 };
    // what follows one whole value is left, as PHP 8.2 leaves it ("i:1;junk" is 1)
    r.value(0).unwrap_or(Value::Bool(false))
}

/// One value read from the front of `b`, and where it ended (the session handler's pieces).
pub fn read_one(b: &[u8]) -> Option<(Value, usize)> {
    let mut r = Reader { b, at: 0 };
    let v = r.value(0)?;
    Some((v, r.at))
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn eat(&mut self, c: u8) -> Option<()> {
        (self.b.get(self.at) == Some(&c)).then(|| self.at += 1)
    }

    /// Up to `end` (not taken past it), the end eaten.
    fn until(&mut self, end: u8) -> Option<&[u8]> {
        let from = self.at;
        let n = self.b[from..].iter().position(|&c| c == end)?;
        self.at = from + n + 1;
        Some(&self.b[from..from + n])
    }

    fn int(&mut self, end: u8) -> Option<i64> {
        std::str::from_utf8(self.until(end)?).ok()?.parse().ok()
    }

    fn len(&mut self) -> Option<usize> {
        let n = self.int(b':')?;
        usize::try_from(n).ok()
    }

    fn string(&mut self) -> Option<Vec<u8>> {
        let n = self.len()?;
        self.eat(b'"')?;
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?.to_vec();
        self.at = end;
        self.eat(b'"')?;
        Some(s)
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > DEEPEST {
            return None;
        }
        let kind = *self.b.get(self.at)?;
        self.at += 1;
        if kind == b'N' {
            self.eat(b';')?;
            return Some(NULL);
        }
        self.eat(b':')?;
        match kind {
            b'b' => match self.int(b';')? {
                0 => Some(Value::Bool(false)),
                1 => Some(Value::Bool(true)),
                _ => None,
            },
            b'i' => Some(Value::Int(self.int(b';')?)),
            b'd' => {
                let t = std::str::from_utf8(self.until(b';')?).ok()?;
                let f = match t {
                    "INF" => f64::INFINITY,
                    "-INF" => f64::NEG_INFINITY,
                    "NAN" => f64::NAN,
                    _ => t.parse().ok()?,
                };
                Some(Value::Float(f))
            }
            b's' => {
                let s = self.string()?;
                self.eat(b';')?;
                Some(Value::from_bytes(s))
            }
            b'a' => {
                let n = self.len()?;
                self.eat(b'{')?;
                let mut arr = Array::new();
                for _ in 0..n {
                    let k = self.key()?;
                    let v = self.value(depth + 1)?;
                    arr.set(k, v);
                }
                self.eat(b'}')?;
                Some(Value::from(arr))
            }
            b'O' => {
                let name = String::from_utf8(self.string()?).ok()?;
                self.eat(b':')?;
                let n = self.len()?;
                self.eat(b'{')?;
                let mut props = Array::new();
                for _ in 0..n {
                    let k = self.key()?;
                    let v = self.value(depth + 1)?;
                    // private and protected properties carry their class: "\0Class\0name", "\0*\0name"
                    let k = match k {
                        Key::Str(s) if s.starts_with('\0') => Key::Str(s.rsplit('\0').next().unwrap_or("").into()),
                        k => k,
                    };
                    props.set(k, v);
                }
                self.eat(b'}')?;
                match rt::new_bare(&name) {
                    Ok(o) => {
                        for (k, v) in props.iter() {
                            rt::set_prop(&o, &k.to_string(), v.clone()).ok()?;
                        }
                        Some(o)
                    }
                    Err(_) => Some(Value::from(props)),
                }
            }
            _ => None,
        }
    }

    fn key(&mut self) -> Option<Key> {
        match self.value(DEEPEST)? {
            Value::Int(i) => Some(Key::Int(i)),
            v @ (Value::Str(_) | Value::Bytes(_)) => Some(Key::of(&v)),
            _ => None,
        }
    }
}

/// `$_SESSION` as the "php" session handler writes it: `key|value` for each key (a key with `|`
/// in it cannot be written that way and is left out, as PHP leaves it out).
pub fn session_encode(session: &Value) -> Result<Vec<u8>, Throw> {
    let mut out = Vec::new();
    if let Value::Array(a) = session {
        for (k, v) in a.iter() {
            let name = k.to_string();
            if name.contains('|') {
                continue;
            }
            out.extend_from_slice(name.as_bytes());
            out.push(b'|');
            write(v, &mut out)?;
        }
    }
    Ok(out)
}

/// What [`session_encode`] wrote, read back; `None` when it is not that.
pub fn session_decode(b: &[u8]) -> Option<Array> {
    let mut out = Array::new();
    let mut at = 0;
    while at < b.len() {
        let bar = b[at..].iter().position(|&c| c == b'|')?;
        let name = String::from_utf8(b[at..at + bar].to_vec()).ok()?;
        at += bar + 1;
        let (v, n) = read_one(&b[at..])?;
        at += n;
        out.set(Key::of(&Value::from(name)), v);
    }
    Some(out)
}
