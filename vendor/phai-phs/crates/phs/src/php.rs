//! A value as PHP 8 has it, for pages converted from PHP (`phs convert`, Phai Studio's
//! docs/phs_blueprint.md พ4 ก3): null, bool, int, float, string, an array that keeps its order, and a
//! function. Its rules are PHP's, from PHP's manual: `==` and `===`, what is true, a float written
//! as text with 14 digits (PHP's `precision`), `round` as PHP rounds, array keys as PHP makes them
//! (`"5"` is 5). PHP's functions the pages use are in [`f`], each taking its arguments as PHP does
//! (`f::number_format(&[x, v(2)])`). A value is shown in a page with `<?= ?>` (as PHP's string) and
//! in a `<script>` as JSON.
//!
//! Written from PHP's documentation, not from PHP's code.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::esc::ToJson;

/// A function as a value (a closure handed to `array_map`): it may throw (`Err`), as PHP's may.
pub type Func = Arc<dyn Fn(&mut [Value]) -> rt::R + Send + Sync>;

/// A PHP value.
#[derive(Clone, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// A string (UTF-8): a `String` so `.=` grows it in place when no one else holds it ([`Value::append`]).
    Str(Arc<String>),
    /// A string that is not UTF-8 (PHP's strings are bytes: `random_bytes`, `pack`, a PDF read
    /// from a file): made by [`Value::from_bytes`], which gives `Str` whenever the bytes are UTF-8.
    /// What reads it as text sees it as UTF-8 with U+FFFD for what is not; what works on bytes
    /// ([`Value::bytes`]: strlen, substr, ord, `.`, hash, base64, pack, files) sees the bytes.
    Bytes(Arc<Bin>),
    Array(Arc<Array>),
    Func(Func),
    /// An object: a handle, so every copy names the same one ([`rt`]).
    Obj(Arc<rt::Obj>),
}

/// The bytes of a string that is not UTF-8 ([`Value::Bytes`]).
#[derive(Clone, Debug)]
pub enum Bin {
    /// Bytes that more bytes cannot make UTF-8 (a PDF, a picture, `random_bytes`).
    Raw(Vec<u8>),
    /// UTF-8 but for its end: a letter begun and not finished (1 to 3 bytes), as `.=` adds a Thai
    /// letter byte by byte. Its next bytes finish the letter and it is `Str` again, nothing copied.
    Pending { text: String, tail: Vec<u8> },
}

impl Bin {
    /// The bytes (a letter not finished: joined, a copy).
    pub fn bytes(&self) -> std::borrow::Cow<'_, [u8]> {
        match self {
            Bin::Raw(b) => std::borrow::Cow::Borrowed(b),
            Bin::Pending { text, tail } => {
                let mut b = Vec::with_capacity(text.len() + tail.len());
                b.extend_from_slice(text.as_bytes());
                b.extend_from_slice(tail);
                std::borrow::Cow::Owned(b)
            }
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Bin::Raw(b) => b.len(),
            Bin::Pending { text, tail } => text.len() + tail.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The byte at `i`, without joining a pending letter.
    pub fn byte(&self, i: usize) -> Option<u8> {
        match self {
            Bin::Raw(b) => b.get(i).copied(),
            Bin::Pending { text, tail } => text.as_bytes().get(i).copied().or_else(|| tail.get(i - text.len()).copied()),
        }
    }
}

/// `text` (UTF-8) and then `more`: `Str`, `Bytes` pending a letter, or raw bytes; only `more`
/// (and up to 3 bytes before it) is looked at, `text` is moved, not copied.
fn joined(mut text: String, mut pending: Vec<u8>, more: &[u8]) -> Value {
    pending.extend_from_slice(more);
    match std::str::from_utf8(&pending) {
        Ok(t) => {
            text.push_str(t);
            Value::Str(Arc::new(text))
        }
        Err(e) => {
            let ok = e.valid_up_to();
            text.push_str(std::str::from_utf8(&pending[..ok]).unwrap_or_default());
            if e.error_len().is_none() {
                Value::Bytes(Arc::new(Bin::Pending { text, tail: pending[ok..].to_vec() }))
            } else {
                let mut b = text.into_bytes();
                b.extend_from_slice(&pending[ok..]);
                Value::Bytes(Arc::new(Bin::Raw(b)))
            }
        }
    }
}


/// An array's key: PHP keeps an integer-looking string as an integer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Int(i64),
    Str(Arc<str>),
}

/// A PHP array: keys in the order they were put in.
#[derive(Clone, Default, Debug)]
pub struct Array {
    /// The items in order; a removed one leaves `None` until the array is closed up.
    items: Vec<Option<(Key, Value)>>,
    index: HashMap<Key, usize>,
    next: i64,
    dead: usize,
}

/// `v(x)`: a value from a Rust literal.
pub fn v(x: impl Into<Value>) -> Value {
    x.into()
}

/// PHP's `null`.
pub const NULL: Value = Value::Null;

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}
impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::Int(n)
    }
}
impl From<i32> for Value {
    fn from(n: i32) -> Value {
        Value::Int(n as i64)
    }
}
impl From<usize> for Value {
    fn from(n: usize) -> Value {
        Value::Int(n as i64)
    }
}
impl From<f64> for Value {
    fn from(n: f64) -> Value {
        Value::Float(n)
    }
}
impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(Arc::new(s.to_owned()))
    }
}
impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s.into())
    }
}
impl From<&String> for Value {
    fn from(s: &String) -> Value {
        Value::Str(Arc::new(s.clone()))
    }
}
impl From<Array> for Value {
    fn from(a: Array) -> Value {
        Value::Array(Arc::new(a))
    }
}
impl From<&Value> for Value {
    fn from(v: &Value) -> Value {
        v.clone()
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(o: Option<T>) -> Value {
        o.map(Into::into).unwrap_or(Value::Null)
    }
}
impl From<Key> for Value {
    fn from(k: Key) -> Value {
        match k {
            Key::Int(n) => Value::Int(n),
            Key::Str(s) => Value::Str(Arc::new(s.to_string())),
        }
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => f.write_str("null"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(n) => write!(f, "{n}"),
            Value::Float(x) => write!(f, "{}", float_text(*x)),
            Value::Str(s) => write!(f, "{s:?}"),
            Value::Bytes(b) => write!(f, "b{:?}", String::from_utf8_lossy(&b.bytes())),
            Value::Array(a) => f.debug_map().entries(a.iter().map(|(k, v)| (Value::from(k.clone()), v))).finish(),
            Value::Func(_) => f.write_str("Closure"),
            Value::Obj(o) => write!(f, "{}#{} {:?}", o.class.name, o.id, Value::from(o.to_array())),
        }
    }
}

/// A function made a value in a page: `func(|a| ...)` for `array_map` (a page throws nothing:
/// what it calls that may is `.page()`'d inside).
pub fn func(f: impl Fn(&[Value]) -> Value + Send + Sync + 'static) -> Value {
    Value::Func(Arc::new(move |a: &mut [Value]| Ok(f(a))))
}

/// A function made a value in converted code: it may throw, as PHP's closures may.
pub fn func_r(f: impl Fn(&mut [Value]) -> rt::R + Send + Sync + 'static) -> Value {
    Value::Func(Arc::new(f))
}

impl Key {
    /// The key PHP makes of a value: `"5"` → 5, `5.7` → 5, `true` → 1, `null` → `""`.
    pub fn of(v: &Value) -> Key {
        match v {
            Value::Int(n) => Key::Int(*n),
            Value::Str(s) => Key::of_str(s),
            Value::Bytes(b) => Key::of_str(&String::from_utf8_lossy(&b.bytes())),
            Value::Bool(b) => Key::Int(*b as i64),
            Value::Float(x) if x.is_finite() => Key::Int(x.trunc() as i64),
            Value::Float(_) => Key::Int(0),
            Value::Null => Key::Str("".into()),
            Value::Array(_) | Value::Func(_) | Value::Obj(_) => Key::Str("".into()),
        }
    }

    /// A string key: an integer written as PHP writes one (no `+`, no leading 0, no spaces) is an integer.
    pub fn of_str(s: &str) -> Key {
        let digits = s.strip_prefix('-').unwrap_or(s);
        let canonical = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && (digits == "0" || !digits.starts_with('0')) && s != "-0";
        match canonical.then(|| s.parse::<i64>().ok()).flatten() {
            Some(n) => Key::Int(n),
            None => Key::Str(s.into()),
        }
    }
}

impl From<&str> for Key {
    fn from(s: &str) -> Key {
        Key::of_str(s)
    }
}
impl From<i64> for Key {
    fn from(n: i64) -> Key {
        Key::Int(n)
    }
}
impl From<i32> for Key {
    fn from(n: i32) -> Key {
        Key::Int(n as i64)
    }
}
impl From<&Value> for Key {
    fn from(v: &Value) -> Key {
        Key::of(v)
    }
}
impl From<Value> for Key {
    fn from(v: Value) -> Key {
        Key::of(&v)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Int(n) => write!(f, "{n}"),
            Key::Str(s) => f.write_str(s),
        }
    }
}

impl Array {
    pub fn new() -> Array {
        Array::default()
    }

    /// `[k => v, v2, ...]`: each item a key (or `None`: the next integer) and a value.
    pub fn of(items: Vec<(Option<Value>, Value)>) -> Array {
        let mut a = Array::new();
        for (k, v) in items {
            match k {
                Some(k) => a.set(Key::of(&k), v),
                None => a.push(v),
            }
        }
        a
    }

    pub fn len(&self) -> usize {
        self.items.len() - self.dead
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, k: &Key) -> Option<&Value> {
        self.index.get(k).and_then(|&i| self.items[i].as_ref()).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, k: &Key) -> Option<&mut Value> {
        let i = *self.index.get(k)?;
        self.items[i].as_mut().map(|(_, v)| v)
    }

    /// `$a[k]` to be written into: made (null) when it is not there.
    pub fn slot(&mut self, k: Key) -> &mut Value {
        if self.get(&k).is_none() {
            self.set(k.clone(), Value::Null);
        }
        let i = self.index[&k];
        &mut self.items[i].as_mut().expect("a live item").1
    }

    /// `$a[]` to be written into: the next index, made (null).
    pub fn push_slot(&mut self) -> &mut Value {
        let k = Key::Int(self.next);
        self.slot(k)
    }

    /// `$a[k] = v`.
    pub fn set(&mut self, k: Key, v: Value) {
        if let Key::Int(n) = k {
            if n >= self.next {
                self.next = n.saturating_add(1);
            }
        }
        match self.index.get(&k) {
            Some(&i) => {
                if let Some(item) = self.items[i].as_mut() {
                    item.1 = v;
                }
            }
            None => {
                self.index.insert(k.clone(), self.items.len());
                self.items.push(Some((k, v)));
            }
        }
    }

    /// `$a[] = v`.
    pub fn push(&mut self, v: Value) {
        let k = Key::Int(self.next);
        self.set(k, v);
    }

    /// `unset($a[k])`: its place left empty, the array closed up when half of it is empty (so
    /// unsetting every item of a large array costs as much as reading it, not its square).
    pub fn remove(&mut self, k: &Key) -> Option<Value> {
        let i = self.index.remove(k)?;
        let (_, v) = self.items[i].take()?;
        self.dead += 1;
        if self.dead > 16 && self.dead * 2 > self.items.len() {
            self.items.retain(Option::is_some);
            self.dead = 0;
            for (n, item) in self.items.iter().enumerate() {
                if let Some((k, _)) = item {
                    self.index.insert(k.clone(), n);
                }
            }
        }
        Some(v)
    }

    /// The pairs in their order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &(Key, Value)> {
        self.items.iter().flatten()
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.iter().map(|(_, v)| v)
    }

    /// The pairs as a vector (to cut and turn around).
    pub fn pairs(&self) -> Vec<&(Key, Value)> {
        self.iter().collect()
    }

    /// Keys 0, 1, 2... in order: a list (JSON's array).
    pub fn is_list(&self) -> bool {
        self.iter().enumerate().all(|(i, (k, _))| *k == Key::Int(i as i64))
    }

    /// The next integer key `$a[]` gives.
    pub fn next_index(&self) -> i64 {
        self.next
    }

    pub fn from_values(values: impl IntoIterator<Item = Value>) -> Array {
        let mut a = Array::new();
        for v in values {
            a.push(v);
        }
        a
    }
}

/// An array literal: `arr([(Some(v("a")), v(1)), (None, v(2))])` (no macro: a page takes none).
pub fn arr<const N: usize>(items: [(Option<Value>, Value); N]) -> Value {
    Value::from(Array::of(Vec::from(items)))
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// `isset()`: set and not null.
    pub fn is_set(&self) -> bool {
        !self.is_null()
    }

    /// What `if ($x)` takes as true.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::Float(x) => *x != 0.0,
            Value::Str(s) => !(s.is_empty() || &**s == "0"),
            Value::Bytes(_) => true,
            Value::Array(a) => !a.is_empty(),
            Value::Func(_) | Value::Obj(_) => true,
        }
    }

    /// `empty()`.
    pub fn empty(&self) -> bool {
        !self.truthy()
    }

    pub fn as_array(&self) -> Option<&Array> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    /// `$a[k]`, null when it is not there (as `$a[k] ?? null`); a string's character by its place.
    pub fn at(&self, k: impl Into<Key>) -> Value {
        let k = k.into();
        match self {
            Value::Array(a) => a.get(&k).cloned().unwrap_or_default(),
            Value::Str(s) => match k {
                Key::Int(n) => {
                    let b = s.as_bytes();
                    let i = if n < 0 { b.len() as i64 + n } else { n };
                    if i >= 0 && (i as usize) < b.len() {
                        // the byte as PHP: one of a Thai letter's three stays that byte, and `.` joins them again
                        Value::from_bytes(vec![b[i as usize]])
                    } else {
                        Value::Null
                    }
                }
                Key::Str(_) => Value::Null,
            },
            Value::Bytes(b) => match k {
                Key::Int(n) => {
                    let i = if n < 0 { b.len() as i64 + n } else { n };
                    match (i >= 0).then(|| b.byte(i as usize)).flatten() {
                        Some(x) => Value::from_bytes(vec![x]),
                        None => Value::Null,
                    }
                }
                Key::Str(_) => Value::Null,
            },
            _ => Value::Null,
        }
    }

    /// `$a->name`: an object's property, or of a value read from JSON or a row (an array here).
    pub fn prop(&self, name: &str) -> Value {
        match self {
            Value::Obj(o) if o.class.name.starts_with("DOM") => dom::get(o, name).unwrap_or_else(|| o.get(name)),
            Value::Obj(o) => o.get(name),
            _ => self.at(Key::Str(name.into())),
        }
    }

    /// `$a ?? $b`.
    pub fn or(self, other: impl Into<Value>) -> Value {
        if self.is_null() {
            other.into()
        } else {
            self
        }
    }

    /// `$a ?: $b`.
    pub fn or_falsy(self, other: impl Into<Value>) -> Value {
        if self.truthy() {
            self
        } else {
            other.into()
        }
    }

    /// `(array)`: an array as it is, null as `[]`, another value as `[value]`.
    pub fn to_array(&self) -> Value {
        match self {
            Value::Array(_) => self.clone(),
            Value::Null => Value::from(Array::new()),
            other => Value::from(Array::from_values([other.clone()])),
        }
    }

    /// `foreach ($a as $k => $v)`: the pairs (none for what is not an array).
    pub fn iter(&self) -> std::vec::IntoIter<(Value, Value)> {
        match self {
            Value::Array(a) => a.iter().map(|(k, v)| (Value::from(k.clone()), v.clone())).collect::<Vec<_>>().into_iter(),
            _ => Vec::new().into_iter(),
        }
    }

    /// `foreach ($a as $v)`.
    pub fn values(&self) -> std::vec::IntoIter<Value> {
        match self {
            Value::Array(a) => a.values().cloned().collect::<Vec<_>>().into_iter(),
            _ => Vec::new().into_iter(),
        }
    }

    /// Calls a function value (`$f(...)`), or anything PHP calls a callable ([`rt::invoke`]).
    pub fn call(&self, args: &[Value]) -> rt::R {
        rt::invoke(self, &mut args.to_vec())
    }

    /// `(int)`.
    pub fn int(&self) -> i64 {
        match self {
            Value::Null => 0,
            Value::Bool(b) => *b as i64,
            Value::Int(n) => *n,
            Value::Float(x) => float_to_int(*x),
            Value::Str(s) => match number_prefix(s) {
                Some(Num::Int(n)) => n,
                Some(Num::Float(x)) => float_to_int(x),
                None => 0,
            },
            Value::Array(a) => !a.is_empty() as i64,
            Value::Bytes(b) => Value::from(String::from_utf8_lossy(&b.bytes()).into_owned()).int(),
            Value::Func(_) | Value::Obj(_) => 1,
        }
    }

    /// `(float)`.
    pub fn float(&self) -> f64 {
        match self {
            Value::Float(x) => *x,
            Value::Str(s) => match number_prefix(s) {
                Some(Num::Int(n)) => n as f64,
                Some(Num::Float(x)) => x,
                None => 0.0,
            },
            Value::Bytes(b) => Value::from(String::from_utf8_lossy(&b.bytes()).into_owned()).float(),
            other => other.int() as f64,
        }
    }

    /// `(string)`, as `echo` writes it.
    pub fn string(&self) -> String {
        self.to_string()
    }

    /// A string of bytes as PHP keeps it: `Str` when they are UTF-8, else `Bytes`.
    pub fn from_bytes(b: Vec<u8>) -> Value {
        match String::from_utf8(b) {
            Ok(s) => Value::Str(Arc::new(s)),
            Err(e) => {
                let ok = e.utf8_error().valid_up_to();
                let pending = e.utf8_error().error_len().is_none();
                let mut b = e.into_bytes();
                if pending {
                    let tail = b.split_off(ok);
                    Value::Bytes(Arc::new(Bin::Pending { text: String::from_utf8(b).unwrap_or_default(), tail }))
                } else {
                    Value::Bytes(Arc::new(Bin::Raw(b)))
                }
            }
        }
    }

    /// `$x .= $y` on a variable: `$y` added to `$x` in place when no other value holds `$x`'s
    /// string (PHP's own way), so a loop that builds a string grows it once, not copies it each
    /// time (a 692 KB INSERT split byte by byte: 300 s and more before, as PHP after). Gives the
    /// new string, as the expression's value.
    pub fn append(&mut self, y: &Value) -> Value {
        let taken = std::mem::take(self);
        *self = match taken {
            Value::Str(s) => {
                let mut text = Arc::try_unwrap(s).unwrap_or_else(|s| (*s).clone());
                match y {
                    Value::Bytes(yb) => joined(text, Vec::new(), &yb.bytes()),
                    _ => {
                        text.push_str(&y.to_string());
                        Value::Str(Arc::new(text))
                    }
                }
            }
            Value::Bytes(bin) => match Arc::try_unwrap(bin).unwrap_or_else(|bin| (*bin).clone()) {
                Bin::Raw(mut b) => {
                    b.extend_from_slice(&y.bytes());
                    Value::Bytes(Arc::new(Bin::Raw(b)))
                }
                Bin::Pending { text, tail } => joined(text, tail, &y.bytes()),
            },
            Value::Null => y.strval(),
            other => joined(other.to_string(), Vec::new(), &y.bytes()),
        };
        self.clone()
    }

    /// `(string)`, `strval()`: a string as it is (bytes that are not UTF-8 kept: a PDF, a picture),
    /// any other value as its text.
    pub fn strval(&self) -> Value {
        match self {
            Value::Str(_) | Value::Bytes(_) => self.clone(),
            other => Value::from(other.string()),
        }
    }

    /// `(string)` as bytes: a `Bytes` string's own, any other value's text.
    pub fn bytes(&self) -> std::borrow::Cow<'_, [u8]> {
        match self {
            Value::Str(s) => std::borrow::Cow::Borrowed(s.as_bytes()),
            Value::Bytes(b) => b.bytes(),
            other => std::borrow::Cow::Owned(other.to_string().into_bytes()),
        }
    }

    /// Whether the value is a string (of either kind).
    pub fn is_string(&self) -> bool {
        matches!(self, Value::Str(_) | Value::Bytes(_))
    }

    /// The number a value is in arithmetic.
    fn num(&self) -> Num {
        match self {
            Value::Int(n) => Num::Int(*n),
            Value::Float(x) => Num::Float(*x),
            Value::Str(s) => number_prefix(s).unwrap_or(Num::Int(0)),
            Value::Bytes(_) => Value::from(self.to_string()).num(),
            other => Num::Int(other.int()),
        }
    }

    /// Whether the value is a number or a numeric string (PHP's `is_numeric`).
    pub fn is_numeric(&self) -> bool {
        match self {
            Value::Int(_) | Value::Float(_) => true,
            Value::Str(s) => numeric_whole(s).is_some(),
            _ => false,
        }
    }

    pub fn add(&self, o: &Value) -> Value {
        if let (Value::Array(a), Value::Array(b)) = (self, o) {
            // array + array: the left's keys kept, the right's added when new
            let mut out = (**a).clone();
            for (k, v) in b.iter() {
                if out.get(k).is_none() {
                    out.set(k.clone(), v.clone());
                }
            }
            return Value::from(out);
        }
        arith(self.num(), o.num(), i64::checked_add, |a, b| a + b)
    }

    pub fn sub(&self, o: &Value) -> Value {
        arith(self.num(), o.num(), i64::checked_sub, |a, b| a - b)
    }

    pub fn mul(&self, o: &Value) -> Value {
        arith(self.num(), o.num(), i64::checked_mul, |a, b| a * b)
    }

    /// `/`: an integer when it divides whole, else a float; by zero gives null here (PHP throws).
    pub fn div(&self, o: &Value) -> Value {
        let (a, b) = (self.num(), o.num());
        if b.f() == 0.0 {
            return Value::Null;
        }
        if let (Num::Int(x), Num::Int(y)) = (a, b) {
            if x % y == 0 {
                return Value::Int(x / y);
            }
        }
        Value::Float(a.f() / b.f())
    }

    /// `%`: of the integers; by zero gives null here (PHP throws).
    pub fn rem(&self, o: &Value) -> Value {
        let (a, b) = (self.int(), o.int());
        if b == 0 {
            return Value::Null;
        }
        Value::Int(a.wrapping_rem(b))
    }

    pub fn pow(&self, o: &Value) -> Value {
        match (self.num(), o.num()) {
            (Num::Int(a), Num::Int(b)) if (0..=u32::MAX as i64).contains(&b) => match a.checked_pow(b as u32) {
                Some(n) => Value::Int(n),
                None => Value::Float((a as f64).powf(b as f64)),
            },
            (a, b) => Value::Float(a.f().powf(b.f())),
        }
    }

    pub fn neg(&self) -> Value {
        match self.num() {
            Num::Int(n) => n.checked_neg().map(Value::Int).unwrap_or(Value::Float(-(n as f64))),
            Num::Float(x) => Value::Float(-x),
        }
    }

    /// `.`.
    pub fn concat(&self, o: &Value) -> Value {
        if matches!(self, Value::Bytes(_)) || matches!(o, Value::Bytes(_)) {
            let mut b = self.bytes().into_owned();
            b.extend_from_slice(&o.bytes());
            return Value::from_bytes(b);
        }
        let mut s = self.to_string();
        s.push_str(&o.to_string());
        Value::from(s)
    }

    /// `===`.
    pub fn same(&self, o: &Value) -> bool {
        if matches!(self, Value::Bytes(_)) || matches!(o, Value::Bytes(_)) {
            return self.is_string() && o.is_string() && self.bytes() == o.bytes();
        }
        match (self, o) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b.iter()).all(|((ka, va), (kb, vb))| ka == kb && va.same(vb)),
            (Value::Func(a), Value::Func(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// `==`, PHP 8's loose comparison. Not `PartialEq`: it is not an equivalence (`"abc" == 0` is
    /// false, `null == false` and `null == []` true, `false == []`...), so it keeps PHP's name.
    #[allow(clippy::should_implement_trait)]
    pub fn eq(&self, o: &Value) -> bool {
        self.cmp_loose(o) == Some(std::cmp::Ordering::Equal)
    }

    pub fn lt(&self, o: &Value) -> bool {
        self.cmp_loose(o) == Some(std::cmp::Ordering::Less)
    }

    pub fn gt(&self, o: &Value) -> bool {
        self.cmp_loose(o) == Some(std::cmp::Ordering::Greater)
    }

    pub fn le(&self, o: &Value) -> bool {
        matches!(self.cmp_loose(o), Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal))
    }

    pub fn ge(&self, o: &Value) -> bool {
        matches!(self.cmp_loose(o), Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal))
    }

    /// `<=>`.
    pub fn spaceship(&self, o: &Value) -> Value {
        Value::Int(match self.cmp_loose(o) {
            Some(std::cmp::Ordering::Less) => -1,
            Some(std::cmp::Ordering::Greater) => 1,
            _ => 0,
        })
    }

    /// PHP 8's comparison of two values (None: not comparable, as NAN).
    pub fn cmp_loose(&self, o: &Value) -> Option<std::cmp::Ordering> {
        use Value::*;
        match (self, o) {
            // a string that is not UTF-8: by its bytes against another string, else as its text
            (Bytes(_), Bytes(_) | Str(_)) | (Str(_), Bytes(_)) => Some(self.bytes().cmp(&o.bytes())),
            (Bytes(b), _) => Value::from(String::from_utf8_lossy(&b.bytes()).into_owned()).cmp_loose(o),
            (_, Bytes(b)) => self.cmp_loose(&Value::from(String::from_utf8_lossy(&b.bytes()).into_owned())),
            (Null, Null) => Some(std::cmp::Ordering::Equal),
            (Bool(_), _) | (_, Bool(_)) | (Null, _) | (_, Null) => {
                // with null on one side a string compares as a string ("" == null)
                match (self, o) {
                    (Null, Str(s)) => Some("".cmp(&**s)),
                    (Str(s), Null) => Some(s.as_str().cmp("")),
                    _ => Some(self.truthy().cmp(&o.truthy())),
                }
            }
            (Str(a), Str(b)) => match (numeric_whole(a), numeric_whole(b)) {
                (Some(x), Some(y)) => x.f().partial_cmp(&y.f()).or_else(|| int_cmp(x, y)),
                _ => Some(a.cmp(b)),
            },
            (Int(_) | Float(_), Str(s)) => match numeric_whole(s) {
                Some(n) => num_cmp(self.num(), n),
                None => Some(self.to_string().as_str().cmp(&**s)),
            },
            (Str(s), Int(_) | Float(_)) => match numeric_whole(s) {
                Some(n) => num_cmp(n, o.num()),
                None => Some(s.as_str().cmp(o.to_string().as_str())),
            },
            (Int(_) | Float(_), Int(_) | Float(_)) => num_cmp(self.num(), o.num()),
            (Array(a), Array(b)) => {
                if a.len() != b.len() {
                    return Some(a.len().cmp(&b.len()));
                }
                for (k, va) in a.iter() {
                    let vb = b.get(k)?;
                    match va.cmp_loose(vb)? {
                        std::cmp::Ordering::Equal => {}
                        other => return Some(other),
                    }
                }
                Some(std::cmp::Ordering::Equal)
            }
            (Array(_), _) => Some(std::cmp::Ordering::Greater),
            (_, Array(_)) => Some(std::cmp::Ordering::Less),
            (Func(_), _) | (_, Func(_)) => None,
            // two objects of one class: their properties, one by one, as PHP compares them
            (Obj(a), Obj(b)) if Arc::ptr_eq(a, b) => Some(std::cmp::Ordering::Equal),
            (Obj(a), Obj(b)) if a.class.name == b.class.name => Value::from(a.to_array()).cmp_loose(&Value::from(b.to_array())),
            (Obj(_), _) | (_, Obj(_)) => None,
        }
    }
}

fn int_cmp(a: Num, b: Num) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => Some(x.cmp(&y)),
        _ => None,
    }
}

fn num_cmp(a: Num, b: Num) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => Some(x.cmp(&y)),
        _ => a.f().partial_cmp(&b.f()),
    }
}

#[derive(Clone, Copy, Debug)]
enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    fn f(self) -> f64 {
        match self {
            Num::Int(n) => n as f64,
            Num::Float(x) => x,
        }
    }
}

fn arith(a: Num, b: Num, int: fn(i64, i64) -> Option<i64>, float: fn(f64, f64) -> f64) -> Value {
    if let (Num::Int(x), Num::Int(y)) = (a, b) {
        if let Some(n) = int(x, y) {
            return Value::Int(n);
        }
    }
    Value::Float(float(a.f(), b.f()))
}

fn float_to_int(x: f64) -> i64 {
    if x.is_finite() && x.abs() < 9.2e18 {
        x.trunc() as i64
    } else {
        0
    }
}

/// A whole string that is a number (spaces around it allowed, as PHP 8's numeric strings).
fn numeric_whole(s: &str) -> Option<Num> {
    let t = s.trim_matches(|c: char| c == ' ' || ('\t'..='\r').contains(&c));
    let (n, used) = number_at(t)?;
    (used == t.len()).then_some(n)
}

/// The number at the start of a string (`"12abc"` → 12), after leading spaces.
fn number_prefix(s: &str) -> Option<Num> {
    let t = s.trim_start_matches(|c: char| c == ' ' || ('\t'..='\r').contains(&c));
    number_at(t).map(|(n, _)| n)
}

fn number_at(s: &str) -> Option<(Num, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - int_start;
    let mut is_float = false;
    if i < b.len() && b[i] == b'.' {
        let f = i + 1;
        let mut j = f;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if digits > 0 || j > f {
            digits += j - f;
            i = j;
            is_float = true;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let e = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > e {
            i = j;
            is_float = true;
        }
    }
    let text = &s[..i];
    if !is_float {
        if let Ok(n) = text.parse::<i64>() {
            return Some((Num::Int(n), i));
        }
    }
    text.parse::<f64>().ok().map(|x| (Num::Float(x), i))
}

/// A float as PHP writes it in a string (`precision` 14): `0.1 + 0.2` is `0.3`, `1e15` is `1.0E+15`.
pub fn float_text(x: f64) -> String {
    if x.is_nan() {
        return "NAN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    g_format(x, 14)
}

/// C's `%.{p}G` as PHP writes it: the exponent as `E+n`, a whole mantissa with `.0`.
fn g_format(x: f64, p: usize) -> String {
    let sci = format!("{:.*e}", p - 1, x);
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if exp < -4 || exp >= p as i32 {
        let mut m = mant.trim_end_matches('0').trim_end_matches('.').to_string();
        if !m.contains('.') {
            m.push_str(".0");
        }
        format!("{m}E{}{}", if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        let s = format!("{:.*}", decimals, x);
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        }
    }
}

/// PHP's `round($x, $places)`: half away from zero, on the value as 15 digits show it (so
/// `round(1.955, 2)` is 1.96 as in PHP).
pub fn round(x: f64, places: i64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let digits = decimal_digits(x);
    let r = round_digits(&digits, places);
    r.parse().unwrap_or(x)
}

/// The value as 15 significant digits, written out without an exponent.
fn decimal_digits(x: f64) -> String {
    let sci = format!("{:.14e}", x);
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i64 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let ds: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    // ds is d.dddd... × 10^exp
    let point = exp + 1;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if point <= 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat((-point) as usize));
        out.push_str(&ds);
    } else if point as usize >= ds.len() {
        out.push_str(&ds);
        out.push_str(&"0".repeat(point as usize - ds.len()));
    } else {
        out.push_str(&ds[..point as usize]);
        out.push('.');
        out.push_str(&ds[point as usize..]);
    }
    out
}

/// A decimal string rounded half away from zero to `places` (negative: to tens, hundreds...).
fn round_digits(s: &str, places: i64) -> String {
    let neg = s.starts_with('-');
    let s = s.trim_start_matches('-');
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let mut all: Vec<u8> = int.bytes().chain(frac.bytes()).map(|b| b - b'0').collect();
    let point = int.len() as i64;
    let keep = point + places;
    if keep < 0 {
        return "0".into();
    }
    let keep = keep as usize;
    if keep < all.len() {
        let up = all[keep] >= 5;
        all.truncate(keep);
        if up {
            let mut i = all.len();
            loop {
                if i == 0 {
                    all.insert(0, 1);
                    return finish(neg, all, point + 1, places);
                }
                i -= 1;
                if all[i] == 9 {
                    all[i] = 0;
                } else {
                    all[i] += 1;
                    break;
                }
            }
        }
    }
    finish(neg, all, point, places)
}

fn finish(neg: bool, mut all: Vec<u8>, point: i64, places: i64) -> String {
    // digits up to the point, zeros for the places cut off before it
    while (all.len() as i64) < point {
        all.push(0);
    }
    let p = point.max(0) as usize;
    let int: String = if p == 0 { "0".into() } else { all[..p].iter().map(|d| (d + b'0') as char).collect() };
    let frac: String = all[p..].iter().take(places.max(0) as usize).map(|d| (d + b'0') as char).collect();
    let mut out = String::new();
    if neg && (int.bytes().any(|b| b != b'0') || frac.bytes().any(|b| b != b'0')) {
        out.push('-');
    }
    out.push_str(&int);
    if !frac.is_empty() {
        out.push('.');
        out.push_str(&frac);
    }
    out
}

impl fmt::Display for Value {
    /// The value as PHP's `(string)` makes it (an array is "Array", as PHP writes it with a warning).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => Ok(()),
            Value::Bool(true) => f.write_str("1"),
            Value::Bool(false) => Ok(()),
            Value::Int(n) => write!(f, "{n}"),
            Value::Float(x) => f.write_str(&float_text(*x)),
            Value::Str(s) => f.write_str(s),
            Value::Bytes(b) => f.write_str(&String::from_utf8_lossy(&b.bytes())),
            Value::Array(_) => f.write_str("Array"),
            Value::Func(_) => f.write_str("Closure"),
            // `(string) $o`: its __toString (an object without one is a TypeError in PHP: its class's name here)
            Value::Obj(o) => match rt::call(self, "__toString", &mut []) {
                Ok(s) => fmt::Display::fmt(&s, f),
                Err(_) => f.write_str(o.class.name),
            },
        }
    }
}

/// `json_encode`'s flags.
pub mod json_flags {
    pub const HEX_TAG: i64 = 1;
    pub const HEX_AMP: i64 = 2;
    pub const HEX_APOS: i64 = 4;
    pub const HEX_QUOT: i64 = 8;
    pub const FORCE_OBJECT: i64 = 16;
    pub const NUMERIC_CHECK: i64 = 32;
    pub const UNESCAPED_SLASHES: i64 = 64;
    pub const PRETTY_PRINT: i64 = 128;
    pub const UNESCAPED_UNICODE: i64 = 256;
    pub const PRESERVE_ZERO_FRACTION: i64 = 1024;
}

/// JSON as `json_encode($v, $flags)` writes it.
pub fn json(v: &Value, flags: i64, out: &mut String) {
    json_at(v, flags, 0, out)
}

fn json_at(v: &Value, flags: i64, depth: usize, out: &mut String) {
    use json_flags::*;
    match v {
        Value::Null | Value::Func(_) => out.push_str(if matches!(v, Value::Func(_)) { "{}" } else { "null" }),
        // JsonSerializable: what jsonSerialize() gives; another object: its properties as an object
        Value::Obj(o) => {
            if rt::find_method(o.class, "jsonSerialize").is_some() {
                let x = rt::call(v, "jsonSerialize", &mut []).unwrap_or_default();
                json_at(&x, flags, depth, out);
            } else {
                json_at(&Value::from(o.public_array()), flags | FORCE_OBJECT, depth, out);
            }
        }
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::Float(x) => {
            if !x.is_finite() {
                out.push('0');
            } else if x.fract() == 0.0 && x.abs() < 1e15 {
                // serialize_precision -1: the shortest that reads back; a whole float keeps .0 only with PRESERVE_ZERO_FRACTION
                out.push_str(&format!("{}", *x as i64));
                if flags & PRESERVE_ZERO_FRACTION != 0 {
                    out.push_str(".0");
                }
            } else {
                let s = format!("{x:?}");
                out.push_str(&s.replace("e", "e+").replace("e+-", "e-"));
            }
        }
        Value::Str(s) => json_str(s, flags, out),
        // not UTF-8: json_encode gives false unless JSON_INVALID_UTF8_SUBSTITUTE (f::json_encode)
        Value::Bytes(b) => json_str(&String::from_utf8_lossy(&b.bytes()), flags, out),
        Value::Array(a) => {
            let pretty = flags & PRETTY_PRINT != 0;
            let nl = |out: &mut String, d: usize| {
                if pretty {
                    out.push('\n');
                    out.push_str(&"    ".repeat(d));
                }
            };
            if a.is_list() && flags & FORCE_OBJECT == 0 {
                if a.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push('[');
                for (i, (_, x)) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    nl(out, depth + 1);
                    json_at(x, flags, depth + 1, out);
                }
                nl(out, depth);
                out.push(']');
            } else {
                if a.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push('{');
                for (i, (k, x)) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    nl(out, depth + 1);
                    json_str(&k.to_string(), flags, out);
                    out.push(':');
                    if pretty {
                        out.push(' ');
                    }
                    json_at(x, flags, depth + 1, out);
                }
                nl(out, depth);
                out.push('}');
            }
        }
    }
}

fn json_str(s: &str, flags: i64, out: &mut String) {
    use json_flags::*;
    out.push('"');
    for c in s.chars() {
        match c {
            '"' if flags & HEX_QUOT != 0 => out.push_str("\\u0022"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if flags & UNESCAPED_SLASHES == 0 => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '<' if flags & HEX_TAG != 0 => out.push_str("\\u003C"),
            '>' if flags & HEX_TAG != 0 => out.push_str("\\u003E"),
            '&' if flags & HEX_AMP != 0 => out.push_str("\\u0026"),
            '\'' if flags & HEX_APOS != 0 => out.push_str("\\u0027"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) > 0x7e && flags & UNESCAPED_UNICODE == 0 => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl ToJson for Value {
    /// In a page's `<script>`: as `json_encode($v, JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES)`;
    /// phs's own escaping for scripts is put on top (`<`, `>`, `&`... as `\uXXXX`).
    fn to_json(&self, out: &mut String) {
        json(self, json_flags::UNESCAPED_UNICODE | json_flags::UNESCAPED_SLASHES, out)
    }
}

/// PHP's functions the converted pages use, each taking its arguments as a list (as PHP passes
/// them): a missing argument is PHP's default.
pub mod datetime;
pub mod f;
pub mod file;
pub mod hash;
pub mod preg;
pub mod proc;
pub mod net;
pub mod dom;
pub mod image;
pub mod mbregex;
pub mod openssl;
pub mod re;
pub mod include;
pub mod reflect;
pub mod sapi;
pub mod serial;
pub mod text;
pub mod rt;

/// What a converted page sees: the value, its makers and PHP's functions.
pub mod prelude {
    pub use super::rt::{self, Ctx, Page, Throw, K, R};
    pub use super::{arr, func, func_r, v, Array, Key, Value, NULL};
    pub use super::f;
    pub use super::{datetime, file, hash, image, openssl, preg, proc, sapi, serial, text};
}

#[cfg(test)]
mod tests;
