//! PHP's own functions, as PHP 8's manual says they work, for converted pages: each takes its
//! arguments as a list (`f::number_format(&[x, v(2)])`); a missing one is PHP's default, a value of
//! the wrong kind is taken as PHP would after its warning. [`by_name`] finds one by the name PHP
//! code passes as a string (`array_map('trim', $a)`).

use std::sync::atomic::{AtomicI64, Ordering};

use super::{json, round as php_round, rt, Array, Key, Value};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

fn has(a: &[Value], i: usize) -> bool {
    a.get(i).is_some_and(|v| !v.is_null())
}

fn s(a: &[Value], i: usize) -> String {
    arg(a, i).to_string()
}

fn list(a: &[Value], i: usize) -> Array {
    a.get(i).and_then(Value::as_array).cloned().unwrap_or_default()
}

// ---- the converter's own ---------------------------------------------------------------

/// `a . b . c`: the values as one string.
pub fn cat(parts: &[Value]) -> Value {
    if parts.iter().any(|p| matches!(p, Value::Bytes(_))) {
        let mut out = Vec::new();
        for p in parts {
            out.extend_from_slice(&p.bytes());
        }
        return Value::from_bytes(out);
    }
    let mut out = String::new();
    for p in parts {
        use std::fmt::Write;
        let _ = write!(out, "{p}");
    }
    Value::from(out)
}

/// What `phs convert` could not write, at the place it was in the PHP: the page that reaches it
/// answers 500 with this message (the converter's report lists each, with its code).
pub fn todo(what: &str) -> Value {
    panic!("phs convert: ยังไม่ได้แปลง / not converted: {what}")
}

// ---- output -------------------------------------------------------------------------------

/// `htmlspecialchars_decode($s)` with PHP 8.1's default ENT_QUOTES | ENT_HTML401: `&amp; &lt; &gt;
/// &quot; &#039; &#39;` back to their characters, in one pass (`&amp;lt;` gives `&lt;`). Other
/// entities stay as they are.
pub fn htmlspecialchars_decode(a: &[Value]) -> Value {
    let text = s(a, 0);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let mut done = false;
        for (ent, c) in [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"'), ("&#039;", '\''), ("&#39;", '\'')] {
            if rest.starts_with(ent) {
                out.push(c);
                rest = &rest[ent.len()..];
                done = true;
                break;
            }
        }
        if !done {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    Value::from(out)
}

/// `htmlspecialchars($s)` with ENT_QUOTES (PHP 8.1's default): `& < > " '`.
pub fn htmlspecialchars(a: &[Value]) -> Value {
    let mut out = String::new();
    for c in s(a, 0).chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            c => out.push(c),
        }
    }
    Value::from(out)
}

/// Text PHP sends out as it is (`<?= $html ?>` without escaping): made trusted HTML for `<?raw ?>`,
/// the same characters as PHP sent. The converter writes it only where PHP did the same.
pub fn raw(v: &Value) -> crate::Html {
    crate::Html::trusted(v.to_string())
}

/// `nl2br($s)`: `<br />` before each line break.
pub fn nl2br(a: &[Value]) -> Value {
    let t = s(a, 0);
    let mut out = String::with_capacity(t.len());
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' if chars.peek() == Some(&'\n') => {
                chars.next();
                out.push_str("<br />\r\n");
            }
            '\n' if chars.peek() == Some(&'\r') => {
                chars.next();
                out.push_str("<br />\n\r");
            }
            '\n' | '\r' => {
                out.push_str("<br />");
                out.push(c);
            }
            c => out.push(c),
        }
    }
    Value::from(out)
}

/// `json_encode($v, $flags)`.
pub fn json_encode(a: &[Value]) -> Value {
    // a string that is not UTF-8 makes it false (JSON_ERROR_UTF8), unless the flags say to
    // write U+FFFD (JSON_INVALID_UTF8_SUBSTITUTE) or leave it out (JSON_INVALID_UTF8_IGNORE: here as U+FFFD too)
    fn has_bytes(v: &Value, depth: usize) -> bool {
        match v {
            Value::Bytes(_) => true,
            Value::Array(a) if depth < 512 => a.values().any(|x| has_bytes(x, depth + 1)),
            _ => false,
        }
    }
    if arg(a, 1).int() & 0x30_0000 == 0 && has_bytes(&arg(a, 0), 0) {
        return Value::Bool(false);
    }
    let mut out = String::new();
    json(&arg(a, 0), arg(a, 1).int(), &mut out);
    Value::from(out)
}

/// `json_decode($s, $assoc)`: objects as arrays (as with `$assoc = true`), null when not JSON.
pub fn json_decode(a: &[Value]) -> Value {
    let t = s(a, 0);
    let mut p = JsonReader { b: t.as_bytes(), i: 0 };
    p.space();
    match p.value(0) {
        Some(v) => {
            p.space();
            if p.i == p.b.len() {
                v
            } else {
                Value::Null
            }
        }
        None => Value::Null,
    }
}

struct JsonReader<'a> {
    b: &'a [u8],
    i: usize,
}

impl JsonReader<'_> {
    fn space(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > 512 {
            return None;
        }
        self.space();
        match *self.b.get(self.i)? {
            b'{' => {
                self.i += 1;
                let mut arr = Array::new();
                self.space();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Some(Value::from(arr));
                }
                loop {
                    self.space();
                    let k = self.string()?;
                    self.space();
                    if self.b.get(self.i) != Some(&b':') {
                        return None;
                    }
                    self.i += 1;
                    let v = self.value(depth + 1)?;
                    arr.set(Key::of_str(&k), v);
                    self.space();
                    match self.b.get(self.i)? {
                        b',' => self.i += 1,
                        b'}' => {
                            self.i += 1;
                            return Some(Value::from(arr));
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut arr = Array::new();
                self.space();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Some(Value::from(arr));
                }
                loop {
                    arr.push(self.value(depth + 1)?);
                    self.space();
                    match self.b.get(self.i)? {
                        b',' => self.i += 1,
                        b']' => {
                            self.i += 1;
                            return Some(Value::from(arr));
                        }
                        _ => return None,
                    }
                }
            }
            b'"' => self.string().map(Value::from),
            b't' if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Some(Value::Bool(true))
            }
            b'f' if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Some(Value::Bool(false))
            }
            b'n' if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Some(Value::Null)
            }
            _ => {
                let start = self.i;
                while self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.b[start..self.i]).ok()?;
                if t.is_empty() {
                    return None;
                }
                if !t.contains(['.', 'e', 'E']) {
                    if let Ok(n) = t.parse::<i64>() {
                        return Some(Value::Int(n));
                    }
                }
                t.parse::<f64>().ok().map(Value::Float)
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        if self.b.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let mut code = self.hex4()?;
                            if (0xD800..0xDC00).contains(&code) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let low = self.hex4()?;
                                code = 0x10000 + ((code - 0xD800) << 10) + (low.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            let ch = char::from_u32(code)?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return None,
                    }
                }
                c if c < 0x20 => return None,
                c => out.push(c),
            }
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
}

// ---- numbers ------------------------------------------------------------------------------

/// `number_format($n, $decimals = 0, $point = '.', $thousands = ',')`.
pub fn number_format(a: &[Value]) -> Value {
    let x = arg(a, 0).float();
    let d = arg(a, 1).int().max(0);
    let point = if a.len() > 2 { s(a, 2) } else { ".".into() };
    let sep = if a.len() > 3 { s(a, 3) } else { ",".into() };
    let r = php_round(x, d);
    let text = format!("{:.*}", d as usize, r.abs());
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push_str(&sep);
        }
        grouped.push(c);
    }
    let mut out = String::new();
    if r < 0.0 && (int.bytes().any(|b| b != b'0') || frac.bytes().any(|b| b != b'0')) {
        out.push('-');
    }
    out.push_str(&grouped);
    if d > 0 {
        out.push_str(&point);
        out.push_str(frac);
    }
    Value::from(out)
}

/// `round($n, $places = 0)`: a float, half away from zero.
pub fn round(a: &[Value]) -> Value {
    Value::Float(php_round(arg(a, 0).float(), arg(a, 1).int()))
}

pub fn ceil(a: &[Value]) -> Value {
    Value::Float(arg(a, 0).float().ceil())
}

pub fn floor(a: &[Value]) -> Value {
    Value::Float(arg(a, 0).float().floor())
}

pub fn abs(a: &[Value]) -> Value {
    match arg(a, 0) {
        Value::Int(n) => n.checked_abs().map(Value::Int).unwrap_or(Value::Float((n as f64).abs())),
        v => match v.add(&Value::Int(0)) {
            Value::Int(n) => Value::Int(n.abs()),
            other => Value::Float(other.float().abs()),
        },
    }
}

pub fn intval(a: &[Value]) -> Value {
    Value::Int(arg(a, 0).int())
}

pub fn floatval(a: &[Value]) -> Value {
    Value::Float(arg(a, 0).float())
}

pub fn strval(a: &[Value]) -> Value {
    arg(a, 0).strval()
}

pub fn boolval(a: &[Value]) -> Value {
    Value::Bool(arg(a, 0).truthy())
}

/// `max(...)`: of the arguments, or of one array.
pub fn max(a: &[Value]) -> Value {
    extreme(a, |x, y| y.gt(x))
}

pub fn min(a: &[Value]) -> Value {
    extreme(a, |x, y| y.lt(x))
}

fn extreme(a: &[Value], better: fn(&Value, &Value) -> bool) -> Value {
    let items: Vec<Value> = if a.len() == 1 { arg(a, 0).values().collect() } else { a.to_vec() };
    let mut best: Option<Value> = None;
    for v in items {
        best = Some(match best {
            Some(b) if !better(&b, &v) => b,
            _ => v,
        });
    }
    best.unwrap_or(Value::Bool(false))
}

pub fn array_sum(a: &[Value]) -> Value {
    arg(a, 0).values().fold(Value::Int(0), |acc, v| acc.add(&v))
}

// ---- strings ------------------------------------------------------------------------------

pub fn strlen(a: &[Value]) -> Value {
    Value::Int(arg(a, 0).bytes().len() as i64)
}

pub fn mb_strlen(a: &[Value]) -> Value {
    Value::Int(s(a, 0).chars().count() as i64)
}

fn trim_set(a: &[Value]) -> Vec<char> {
    if a.len() > 1 {
        let spec: Vec<char> = s(a, 1).chars().collect();
        let mut set = Vec::new();
        let mut i = 0;
        while i < spec.len() {
            // "a..z": a range
            if i + 3 < spec.len() && spec[i + 1] == '.' && spec[i + 2] == '.' {
                for c in spec[i]..=spec[i + 3] {
                    set.push(c);
                }
                i += 4;
            } else {
                set.push(spec[i]);
                i += 1;
            }
        }
        set
    } else {
        vec![' ', '\t', '\n', '\r', '\0', '\u{b}']
    }
}

pub fn trim(a: &[Value]) -> Value {
    let set = trim_set(a);
    Value::from(s(a, 0).trim_matches(|c| set.contains(&c)).to_string())
}

pub fn rtrim(a: &[Value]) -> Value {
    let set = trim_set(a);
    Value::from(s(a, 0).trim_end_matches(|c| set.contains(&c)).to_string())
}

pub fn ltrim(a: &[Value]) -> Value {
    let set = trim_set(a);
    Value::from(s(a, 0).trim_start_matches(|c| set.contains(&c)).to_string())
}

pub fn strtoupper(a: &[Value]) -> Value {
    Value::from(s(a, 0).to_ascii_uppercase())
}

pub fn strtolower(a: &[Value]) -> Value {
    Value::from(s(a, 0).to_ascii_lowercase())
}

pub fn mb_strtolower(a: &[Value]) -> Value {
    Value::from(s(a, 0).to_lowercase())
}

pub fn mb_strtoupper(a: &[Value]) -> Value {
    Value::from(s(a, 0).to_uppercase())
}

pub fn ucfirst(a: &[Value]) -> Value {
    let t = s(a, 0);
    let mut b = t.into_bytes();
    if let Some(c) = b.first_mut() {
        c.make_ascii_uppercase();
    }
    Value::from(String::from_utf8_lossy(&b).into_owned())
}

/// The start and length PHP's `substr` takes, over `len` units.
fn span(len: i64, start: i64, length: Option<i64>) -> (usize, usize) {
    let st = if start < 0 { (len + start).max(0) } else { start.min(len) };
    let end = match length {
        None => len,
        Some(l) if l < 0 => (len + l).max(st),
        Some(l) => (st + l).min(len),
    };
    (st as usize, end.max(st) as usize)
}

/// `substr($s, $start, $length = null)`, in bytes as PHP's (a cut inside a Thai letter is kept as
/// the bytes PHP gives, shown as U+FFFD).
pub fn substr(a: &[Value]) -> Value {
    let t = arg(a, 0);
    let b = t.bytes();
    let (st, end) = span(b.len() as i64, arg(a, 1).int(), has(a, 2).then(|| arg(a, 2).int()));
    Value::from_bytes(b[st..end].to_vec())
}

/// `mb_substr`: in characters.
pub fn mb_substr(a: &[Value]) -> Value {
    let chars: Vec<char> = s(a, 0).chars().collect();
    let (st, end) = span(chars.len() as i64, arg(a, 1).int(), has(a, 2).then(|| arg(a, 2).int()));
    Value::from(chars[st..end].iter().collect::<String>())
}

/// `mb_strimwidth($s, $start, $width, $marker = '')`: wide letters (CJK) count 2; Thai counts 1.
/// A character's width as mbstring counts it: 2 for the wide and full-width ones of East Asia
/// (its table's ranges), 1 for the rest.
fn char_width(c: &char) -> usize {
    const WIDE: &[(char, char)] = &[
        ('\u{1100}', '\u{115F}'),
        ('\u{2E80}', '\u{A4CF}'),
        ('\u{AC00}', '\u{D7A3}'),
        ('\u{F900}', '\u{FAFF}'),
        ('\u{FE30}', '\u{FE4F}'),
        ('\u{FF00}', '\u{FF60}'),
        ('\u{FFE0}', '\u{FFE6}'),
        ('\u{20000}', '\u{2FFFD}'),
        ('\u{30000}', '\u{3FFFD}'),
    ];
    if WIDE.iter().any(|(a, b)| (a..=b).contains(&c)) {
        2
    } else {
        1
    }
}

/// `mb_strwidth($string, $encoding = null)`: the text's width (UTF-8).
pub fn mb_strwidth(a: &[Value]) -> Value {
    Value::Int(s(a, 0).chars().map(|c| char_width(&c)).sum::<usize>() as i64)
}

pub fn mb_strimwidth(a: &[Value]) -> Value {
    let chars: Vec<char> = s(a, 0).chars().skip(arg(a, 1).int().max(0) as usize).collect();
    let width = arg(a, 2).int().max(0) as usize;
    let marker = s(a, 3);
    let w = char_width;
    let total: usize = chars.iter().map(w).sum();
    if total <= width {
        return Value::from(chars.into_iter().collect::<String>());
    }
    let room = width.saturating_sub(marker.chars().map(|c| w(&c)).sum());
    let mut out = String::new();
    let mut used = 0;
    for c in chars {
        if used + w(&c) > room {
            break;
        }
        used += w(&c);
        out.push(c);
    }
    out.push_str(&marker);
    Value::from(out)
}

pub fn strpos(a: &[Value]) -> Value {
    let (h, n) = (s(a, 0), s(a, 1));
    let from = arg(a, 2).int();
    let (st, _) = span(h.len() as i64, from, None);
    match h.get(st..).and_then(|t| t.find(&n)) {
        Some(i) => Value::Int((st + i) as i64),
        None => Value::Bool(false),
    }
}

pub fn strrpos(a: &[Value]) -> Value {
    match s(a, 0).rfind(&s(a, 1)) {
        Some(i) => Value::Int(i as i64),
        None => Value::Bool(false),
    }
}

pub fn str_contains(a: &[Value]) -> Value {
    Value::Bool(s(a, 0).contains(&s(a, 1)))
}

pub fn str_starts_with(a: &[Value]) -> Value {
    Value::Bool(s(a, 0).starts_with(&s(a, 1)))
}

pub fn str_ends_with(a: &[Value]) -> Value {
    Value::Bool(s(a, 0).ends_with(&s(a, 1)))
}

/// `str_replace($search, $replace, $subject)`: each search (a string or a list) in turn.
pub fn str_replace(a: &[Value]) -> Value {
    let searches: Vec<Value> = match arg(a, 0) {
        Value::Array(x) => x.values().cloned().collect(),
        v => vec![v],
    };
    let replaces: Option<Vec<Value>> = arg(a, 1).as_array().map(|x| x.values().cloned().collect());
    let one = |mut t: String| {
        for (i, se) in searches.iter().enumerate() {
            let se = se.to_string();
            if se.is_empty() {
                continue;
            }
            let rep = match &replaces {
                Some(r) => r.get(i).map(|v| v.to_string()).unwrap_or_default(),
                None => s(a, 1),
            };
            t = t.replace(&se, &rep);
        }
        t
    };
    match arg(a, 2) {
        Value::Array(x) => {
            let mut out = Array::new();
            for (k, v) in x.iter() {
                out.set(k.clone(), Value::from(one(v.to_string())));
            }
            Value::from(out)
        }
        v => Value::from(one(v.to_string())),
    }
}

/// `str_pad($s, $length, $pad = ' ', STR_PAD_RIGHT)`; 0 = STR_PAD_LEFT, 2 = STR_PAD_BOTH.
pub fn str_pad(a: &[Value]) -> Value {
    let t = s(a, 0);
    let len = arg(a, 1).int().max(0) as usize;
    let pad = if a.len() > 2 { s(a, 2) } else { " ".into() };
    let kind = if a.len() > 3 { arg(a, 3).int() } else { 1 };
    if len <= t.len() || pad.is_empty() {
        return Value::from(t);
    }
    let need = len - t.len();
    let fill = |n: usize| pad.bytes().cycle().take(n).map(char::from).collect::<String>();
    Value::from(match kind {
        0 => format!("{}{t}", fill(need)),
        2 => format!("{}{t}{}", fill(need / 2), fill(need - need / 2)),
        _ => format!("{t}{}", fill(need)),
    })
}

pub fn str_repeat(a: &[Value]) -> Value {
    Value::from(s(a, 0).repeat(arg(a, 1).int().clamp(0, 1 << 20) as usize))
}

/// `explode($sep, $s, $limit = PHP_INT_MAX)`.
pub fn explode(a: &[Value]) -> Value {
    let (sep, t) = (s(a, 0), s(a, 1));
    if sep.is_empty() {
        return Value::Bool(false);
    }
    let mut parts: Vec<String> = t.split(sep.as_str()).map(String::from).collect();
    if has(a, 2) {
        let limit = arg(a, 2).int();
        if limit > 0 && parts.len() as i64 > limit {
            let rest = parts[limit as usize - 1..].join(&sep);
            parts.truncate(limit as usize - 1);
            parts.push(rest);
        } else if limit < 0 {
            let keep = (parts.len() as i64 + limit).max(0) as usize;
            parts.truncate(keep);
        } else if limit == 0 && parts.len() > 1 {
            parts = vec![t];
        }
    }
    Value::from(Array::from_values(parts.into_iter().map(Value::from)))
}

/// `implode($sep, $list)` (also `implode($list)` and the old order `implode($list, $sep)`).
pub fn implode(a: &[Value]) -> Value {
    let (sep, items) = match (arg(a, 0), arg(a, 1)) {
        (Value::Array(x), Value::Null) => (String::new(), x),
        (Value::Array(x), sep) => (sep.to_string(), x),
        (sep, Value::Array(x)) => (sep.to_string(), x),
        _ => return Value::from(""),
    };
    Value::from(items.values().map(|v| v.to_string()).collect::<Vec<_>>().join(&sep))
}

pub fn join(a: &[Value]) -> Value {
    implode(a)
}

/// `rawurlencode`: every byte but `A-Z a-z 0-9 - _ . ~` as %XX.
pub fn rawurlencode(a: &[Value]) -> Value {
    Value::from(url_bytes(&a.first().map(|v| v.bytes().into_owned()).unwrap_or_default(), false))
}

/// `urlencode`: as rawurlencode, a space as `+` and `~` encoded.
pub fn urlencode(a: &[Value]) -> Value {
    Value::from(url_bytes(&a.first().map(|v| v.bytes().into_owned()).unwrap_or_default(), true))
}

fn url_encode(t: &str, form: bool) -> String {
    url_bytes(t.as_bytes(), form)
}

/// Bytes %-encoded: `form` as urlencode (a space `+`), else as rawurlencode.
pub fn url_bytes(t: &[u8], form: bool) -> String {
    let mut out = String::new();
    for &b in t {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
            b'~' if !form => out.push('~'),
            b' ' if form => out.push('+'),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `http_build_query($data)`: `k=v&k2=v2`, nested arrays as `k[i]=v`.
pub fn http_build_query(a: &[Value]) -> Value {
    fn walk(prefix: Option<String>, v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Array(x) => {
                for (k, item) in x.iter() {
                    let name = match &prefix {
                        Some(p) => format!("{p}[{k}]"),
                        None => k.to_string(),
                    };
                    walk(Some(name), item, out);
                }
            }
            Value::Null => {}
            other => {
                let text = match other {
                    Value::Bool(b) => (if *b { "1" } else { "0" }).to_string(),
                    o => o.to_string(),
                };
                out.push(format!("{}={}", url_encode(prefix.as_deref().unwrap_or(""), true), url_encode(&text, true)));
            }
        }
    }
    let mut out = Vec::new();
    walk(None, &arg(a, 0), &mut out);
    Value::from(out.join("&"))
}

/// `sprintf($format, ...)`: `%s %d %u %f %F %e %x %X %o %b %c %%`, with `n$`, flags `- + 0 ' `,
/// width and precision.
pub fn sprintf(a: &[Value]) -> Value {
    let fmt: Vec<char> = s(a, 0).chars().collect();
    let mut out = String::new();
    let mut next = 1;
    let mut i = 0;
    while i < fmt.len() {
        let c = fmt[i];
        i += 1;
        if c != '%' {
            out.push(c);
            continue;
        }
        if fmt.get(i) == Some(&'%') {
            out.push('%');
            i += 1;
            continue;
        }
        // argnum$
        let mut argn = None;
        let mut j = i;
        while j < fmt.len() && fmt[j].is_ascii_digit() {
            j += 1;
        }
        if j > i && fmt.get(j) == Some(&'$') {
            argn = fmt[i..j].iter().collect::<String>().parse::<usize>().ok();
            i = j + 1;
        }
        let (mut left, mut plus, mut pad) = (false, false, ' ');
        loop {
            match fmt.get(i) {
                Some('-') => left = true,
                Some('+') => plus = true,
                Some('0') => pad = '0',
                Some(' ') => pad = ' ',
                Some('\'') => {
                    i += 1;
                    pad = *fmt.get(i).unwrap_or(&' ');
                }
                _ => break,
            }
            i += 1;
        }
        let mut width = 0usize;
        while let Some(d) = fmt.get(i).and_then(|c| c.to_digit(10)) {
            width = width * 10 + d as usize;
            i += 1;
        }
        let mut prec = None;
        if fmt.get(i) == Some(&'.') {
            i += 1;
            let mut p = 0usize;
            while let Some(d) = fmt.get(i).and_then(|c| c.to_digit(10)) {
                p = p * 10 + d as usize;
                i += 1;
            }
            prec = Some(p);
        }
        let Some(&spec) = fmt.get(i) else { break };
        i += 1;
        let v = match argn {
            Some(n) => arg(a, n),
            None => {
                let v = arg(a, next);
                next += 1;
                v
            }
        };
        let body = match spec {
            's' => {
                let t = v.to_string();
                match prec {
                    Some(p) => t.chars().take(p).collect(),
                    None => t,
                }
            }
            'd' | 'i' => {
                let n = v.int();
                if plus && n >= 0 {
                    format!("+{n}")
                } else {
                    n.to_string()
                }
            }
            'u' => (v.int() as u64).to_string(),
            'f' | 'F' => {
                let x = php_round(v.float(), prec.unwrap_or(6) as i64);
                let t = format!("{:.*}", prec.unwrap_or(6), x);
                if plus && x >= 0.0 {
                    format!("+{t}")
                } else {
                    t
                }
            }
            'e' | 'E' => {
                let t = format!("{:.*e}", prec.unwrap_or(6), v.float());
                let (m, e) = t.split_once('e').unwrap_or((&t, "0"));
                let e: i32 = e.parse().unwrap_or(0);
                let t = format!("{m}e{}{}", if e < 0 { '-' } else { '+' }, e.abs());
                if spec == 'E' {
                    t.to_uppercase()
                } else {
                    t
                }
            }
            'x' => format!("{:x}", v.int()),
            'X' => format!("{:X}", v.int()),
            'o' => format!("{:o}", v.int()),
            'b' => format!("{:b}", v.int()),
            'c' => char::from_u32(v.int() as u32).map(String::from).unwrap_or_default(),
            other => format!("%{other}"),
        };
        let n = body.chars().count();
        if n >= width {
            out.push_str(&body);
        } else if left {
            out.push_str(&body);
            out.extend(std::iter::repeat_n(if pad == '0' { ' ' } else { pad }, width - n));
        } else if pad == '0' && (body.starts_with('-') || body.starts_with('+')) && "dieEfF".contains(spec) {
            out.push_str(&body[..1]);
            out.extend(std::iter::repeat_n('0', width - n));
            out.push_str(&body[1..]);
        } else {
            out.extend(std::iter::repeat_n(pad, width - n));
            out.push_str(&body);
        }
    }
    Value::from(out)
}

// ---- types --------------------------------------------------------------------------------

pub fn is_array(a: &[Value]) -> Value {
    Value::Bool(matches!(arg(a, 0), Value::Array(_)))
}

pub fn is_string(a: &[Value]) -> Value {
    Value::Bool(arg(a, 0).is_string())
}

pub fn is_int(a: &[Value]) -> Value {
    Value::Bool(matches!(arg(a, 0), Value::Int(_)))
}

pub fn is_float(a: &[Value]) -> Value {
    Value::Bool(matches!(arg(a, 0), Value::Float(_)))
}

pub fn is_bool(a: &[Value]) -> Value {
    Value::Bool(matches!(arg(a, 0), Value::Bool(_)))
}

pub fn is_null(a: &[Value]) -> Value {
    Value::Bool(arg(a, 0).is_null())
}

pub fn is_numeric(a: &[Value]) -> Value {
    Value::Bool(arg(a, 0).is_numeric())
}

pub fn is_scalar(a: &[Value]) -> Value {
    Value::Bool(matches!(arg(a, 0), Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_)))
}

pub fn is_callable(a: &[Value]) -> Value {
    Value::Bool(match arg(a, 0) {
        Value::Func(_) => true,
        Value::Str(n) => by_name(&n).is_some(),
        _ => false,
    })
}

// ---- arrays -------------------------------------------------------------------------------

/// `count($a)` (also `sizeof`): of an array; 1 for another value as PHP 7 gave (PHP 8 throws).
pub fn count(a: &[Value]) -> Value {
    Value::Int(match arg(a, 0) {
        Value::Array(x) => x.len() as i64,
        Value::Null => 0,
        _ => 1,
    })
}

pub fn sizeof(a: &[Value]) -> Value {
    count(a)
}

/// Calls a callback value: a function, or the name of PHP's own function.
pub fn call(f: &Value, args: &[Value]) -> rt::R {
    rt::invoke(f, &mut args.to_vec())
}

/// `array_map($f, $a, ...)`: one list keeps its keys (string keys too); several give a list.
pub fn array_map(a: &[Value]) -> rt::R {
    let f = arg(a, 0);
    if a.len() <= 2 {
        let mut out = Array::new();
        for (k, v) in list(a, 1).iter() {
            out.set(k.clone(), if f.is_null() { v.clone() } else { call(&f, std::slice::from_ref(v))? });
        }
        return Ok(Value::from(out));
    }
    let lists: Vec<Vec<Value>> = (1..a.len()).map(|i| arg(a, i).values().collect()).collect();
    let n = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = Array::new();
    for i in 0..n {
        let args: Vec<Value> = lists.iter().map(|l| l.get(i).cloned().unwrap_or_default()).collect();
        out.push(if f.is_null() { Value::from(Array::from_values(args)) } else { call(&f, &args)? });
    }
    Ok(Value::from(out))
}

/// `array_filter($a, $f = null, $mode = 0)`: keys kept; mode 2 = USE_KEY, 1 = USE_BOTH.
pub fn array_filter(a: &[Value]) -> rt::R {
    let f = arg(a, 1);
    let mode = arg(a, 2).int();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        let keep = if f.is_null() {
            v.truthy()
        } else {
            match mode {
                2 => call(&f, &[Value::from(k.clone())])?,
                1 => call(&f, &[v.clone(), Value::from(k.clone())])?,
                _ => call(&f, std::slice::from_ref(v))?,
            }
            .truthy()
        };
        if keep {
            out.set(k.clone(), v.clone());
        }
    }
    Ok(Value::from(out))
}

pub fn array_keys(a: &[Value]) -> Value {
    let x = list(a, 0);
    if a.len() > 1 {
        let want = arg(a, 1);
        let strict = arg(a, 2).truthy();
        return Value::from(Array::from_values(x.iter().filter(|(_, v)| if strict { v.same(&want) } else { v.eq(&want) }).map(|(k, _)| Value::from(k.clone()))));
    }
    Value::from(Array::from_values(x.keys().cloned().map(Value::from)))
}

pub fn array_values(a: &[Value]) -> Value {
    Value::from(Array::from_values(list(a, 0).values().cloned()))
}

pub fn array_reverse(a: &[Value]) -> Value {
    let keep = arg(a, 1).truthy();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter().rev() {
        match k {
            Key::Int(_) if !keep => out.push(v.clone()),
            k => out.set(k.clone(), v.clone()),
        }
    }
    Value::from(out)
}

/// `array_merge(...)`: integer keys numbered again, string keys replaced by later ones.
pub fn array_merge(a: &[Value]) -> Value {
    let mut out = Array::new();
    for x in a {
        if let Value::Array(x) = x {
            for (k, v) in x.iter() {
                match k {
                    Key::Int(_) => out.push(v.clone()),
                    k => out.set(k.clone(), v.clone()),
                }
            }
        }
    }
    Value::from(out)
}

/// `array_replace(...)`: every key of the later replaces the earlier's.
pub fn array_replace(a: &[Value]) -> Value {
    let mut out = Array::new();
    for x in a {
        if let Value::Array(x) = x {
            for (k, v) in x.iter() {
                out.set(k.clone(), v.clone());
            }
        }
    }
    Value::from(out)
}

pub fn array_combine(a: &[Value]) -> Value {
    let (k, v) = (list(a, 0), list(a, 1));
    if k.len() != v.len() {
        return Value::Bool(false);
    }
    let mut out = Array::new();
    for (key, val) in k.values().zip(v.values()) {
        out.set(Key::of(key), val.clone());
    }
    Value::from(out)
}

pub fn array_flip(a: &[Value]) -> Value {
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        if matches!(v, Value::Int(_) | Value::Str(_)) {
            out.set(Key::of(v), Value::from(k.clone()));
        }
    }
    Value::from(out)
}

/// `array_column($rows, $column, $index = null)`.
pub fn array_column(a: &[Value]) -> Value {
    let col = arg(a, 1);
    let idx = arg(a, 2);
    let mut out = Array::new();
    for row in list(a, 0).values() {
        let value = if col.is_null() { Some(row.clone()) } else { row.as_array().and_then(|r| r.get(&Key::of(&col)).cloned()) };
        let Some(value) = value else { continue };
        match row.as_array().filter(|_| !idx.is_null()).and_then(|r| r.get(&Key::of(&idx)).cloned()) {
            Some(k) => out.set(Key::of(&k), value),
            None => out.push(value),
        }
    }
    Value::from(out)
}

pub fn in_array(a: &[Value]) -> Value {
    let want = arg(a, 0);
    let strict = arg(a, 2).truthy();
    Value::Bool(list(a, 1).values().any(|v| if strict { v.same(&want) } else { v.eq(&want) }))
}

pub fn array_search(a: &[Value]) -> Value {
    let want = arg(a, 0);
    let strict = arg(a, 2).truthy();
    list(a, 1).iter().find(|(_, v)| if strict { v.same(&want) } else { v.eq(&want) }).map(|(k, _)| Value::from(k.clone())).unwrap_or(Value::Bool(false))
}

pub fn array_key_exists(a: &[Value]) -> Value {
    Value::Bool(list(a, 1).get(&Key::of(&arg(a, 0))).is_some())
}

pub fn array_key_first(a: &[Value]) -> Value {
    list(a, 0).keys().next().cloned().map(Value::from).unwrap_or_default()
}

pub fn array_key_last(a: &[Value]) -> Value {
    list(a, 0).keys().last().cloned().map(Value::from).unwrap_or_default()
}

/// `array_slice($a, $offset, $length = null, $preserve_keys = false)`.
pub fn array_slice(a: &[Value]) -> Value {
    let x = list(a, 0);
    let (st, end) = span(x.len() as i64, arg(a, 1).int(), has(a, 2).then(|| arg(a, 2).int()));
    let keep = arg(a, 3).truthy();
    let mut out = Array::new();
    for (k, v) in x.pairs()[st..end].iter().copied() {
        match k {
            Key::Int(_) if !keep => out.push(v.clone()),
            k => out.set(k.clone(), v.clone()),
        }
    }
    Value::from(out)
}

pub fn array_chunk(a: &[Value]) -> Value {
    let size = arg(a, 1).int().max(1) as usize;
    let keep = arg(a, 2).truthy();
    let mut out = Array::new();
    for chunk in list(a, 0).pairs().chunks(size) {
        let mut c = Array::new();
        for (k, v) in chunk {
            if keep {
                c.set(k.clone(), v.clone());
            } else {
                c.push(v.clone());
            }
        }
        out.push(Value::from(c));
    }
    Value::from(out)
}

/// `array_unique($a)`: the first of each value (compared as strings), keys kept.
pub fn array_unique(a: &[Value]) -> Value {
    let mut seen = std::collections::HashSet::new();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        if seen.insert(v.to_string()) {
            out.set(k.clone(), v.clone());
        }
    }
    Value::from(out)
}

pub fn array_diff_key(a: &[Value]) -> Value {
    let others: Vec<Array> = (1..a.len()).map(|i| list(a, i)).collect();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        if others.iter().all(|o| o.get(k).is_none()) {
            out.set(k.clone(), v.clone());
        }
    }
    Value::from(out)
}

pub fn array_diff(a: &[Value]) -> Value {
    let others: Vec<String> = (1..a.len()).flat_map(|i| list(a, i).values().map(|v| v.to_string()).collect::<Vec<_>>()).collect();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        if !others.contains(&v.to_string()) {
            out.set(k.clone(), v.clone());
        }
    }
    Value::from(out)
}

pub fn array_intersect_key(a: &[Value]) -> Value {
    let others: Vec<Array> = (1..a.len()).map(|i| list(a, i)).collect();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        if others.iter().all(|o| o.get(k).is_some()) {
            out.set(k.clone(), v.clone());
        }
    }
    Value::from(out)
}

pub fn array_intersect_assoc(a: &[Value]) -> Value {
    let others: Vec<Array> = (1..a.len()).map(|i| list(a, i)).collect();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        if others.iter().all(|o| o.get(k).is_some_and(|w| w.to_string() == v.to_string())) {
            out.set(k.clone(), v.clone());
        }
    }
    Value::from(out)
}

/// `array_unshift($a, ...)` as a value: the array with the values before (PHP changes `$a`).
pub fn array_unshift(a: &[Value]) -> Value {
    let mut out = Array::new();
    for v in &a[1.min(a.len())..] {
        out.push(v.clone());
    }
    for (k, v) in list(a, 0).iter() {
        match k {
            Key::Int(_) => out.push(v.clone()),
            k => out.set(k.clone(), v.clone()),
        }
    }
    Value::from(out)
}

pub fn array_fill(a: &[Value]) -> Value {
    let start = arg(a, 0).int();
    let mut out = Array::new();
    for i in 0..arg(a, 1).int().clamp(0, 1 << 20) {
        out.set(Key::Int(start + i), arg(a, 2));
    }
    Value::from(out)
}

/// `range($a, $b, $step = 1)` of integers.
pub fn range(a: &[Value]) -> Value {
    let (from, to) = (arg(a, 0).int(), arg(a, 1).int());
    let step = if has(a, 2) { arg(a, 2).int().abs().max(1) } else { 1 };
    let mut out = Array::new();
    let mut i = from;
    let mut n = 0;
    while n < 1 << 20 && if from <= to { i <= to } else { i >= to } {
        out.push(Value::Int(i));
        i = if from <= to { i + step } else { i - step };
        n += 1;
    }
    Value::from(out)
}

// ---- dates --------------------------------------------------------------------------------

/// The zone `date()` writes in, seconds east of UTC (PHP's `date.timezone`); Thailand's +07:00
/// unless the site sets another ([`set_zone`]).
static ZONE: AtomicI64 = AtomicI64::new(7 * 3600);

pub fn set_zone(seconds_east: i64) {
    ZONE.store(seconds_east, Ordering::Relaxed);
}

pub fn zone() -> i64 {
    ZONE.load(Ordering::Relaxed)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Days since 1970-01-01 of a date (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The date of a day counted from 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// `date($format, $timestamp = time())`, in the site's zone.
pub fn date(a: &[Value]) -> Value {
    let ts = if has(a, 1) { arg(a, 1).int() } else { now() };
    Value::from(date_text(&s(a, 0), ts, zone()))
}

/// A timestamp written as `date()`'s format says, `zone` seconds east of UTC.
pub fn date_text(format: &str, ts: i64, zone: i64) -> String {
    let local = ts + zone;
    let days = local.div_euclid(86400);
    let secs = local.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let (h, i, sec) = (secs / 3600, secs % 3600 / 60, secs % 60);
    let wd = (days + 4).rem_euclid(7); // 1970-01-01 was a Thursday
    let doy = days - days_from_civil(y, 1, 1);
    let mdays = [31, if leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(m - 1) as usize];
    let off = |colon: bool| {
        let sign = if zone < 0 { '-' } else { '+' };
        let z = zone.abs();
        if colon {
            format!("{sign}{:02}:{:02}", z / 3600, z % 3600 / 60)
        } else {
            format!("{sign}{:02}{:02}", z / 3600, z % 3600 / 60)
        }
    };
    let mut out = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        match c {
            'd' => out.push_str(&format!("{d:02}")),
            'j' => out.push_str(&d.to_string()),
            'D' => out.push_str(&DAYS[wd as usize][..3]),
            'l' => out.push_str(DAYS[wd as usize]),
            'N' => out.push_str(&(if wd == 0 { 7 } else { wd }).to_string()),
            'w' => out.push_str(&wd.to_string()),
            'z' => out.push_str(&doy.to_string()),
            'S' => out.push_str(match d {
                1 | 21 | 31 => "st",
                2 | 22 => "nd",
                3 | 23 => "rd",
                _ => "th",
            }),
            'F' => out.push_str(MONTHS[(m - 1) as usize]),
            'M' => out.push_str(&MONTHS[(m - 1) as usize][..3]),
            'm' => out.push_str(&format!("{m:02}")),
            'n' => out.push_str(&m.to_string()),
            't' => out.push_str(&mdays.to_string()),
            'L' => out.push(if leap(y) { '1' } else { '0' }),
            'Y' => out.push_str(&y.to_string()),
            'y' => out.push_str(&format!("{:02}", y.rem_euclid(100))),
            'a' => out.push_str(if h < 12 { "am" } else { "pm" }),
            'A' => out.push_str(if h < 12 { "AM" } else { "PM" }),
            'g' => out.push_str(&(if h % 12 == 0 { 12 } else { h % 12 }).to_string()),
            'G' => out.push_str(&h.to_string()),
            'h' => out.push_str(&format!("{:02}", if h % 12 == 0 { 12 } else { h % 12 })),
            'H' => out.push_str(&format!("{h:02}")),
            'i' => out.push_str(&format!("{i:02}")),
            's' => out.push_str(&format!("{sec:02}")),
            'u' => out.push_str("000000"),
            'v' => out.push_str("000"),
            'O' => out.push_str(&off(false)),
            'P' => out.push_str(&off(true)),
            'Z' => out.push_str(&zone.to_string()),
            'U' => out.push_str(&ts.to_string()),
            'c' => out.push_str(&format!("{y:04}-{m:02}-{d:02}T{h:02}:{i:02}:{sec:02}{}", off(true))),
            'r' => out.push_str(&format!("{}, {d:02} {} {y:04} {h:02}:{i:02}:{sec:02} {}", &DAYS[wd as usize][..3], &MONTHS[(m - 1) as usize][..3], off(false))),
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// `strtotime($datetime, $baseTimestamp = null)`: PHP's date formats ([`super::datetime`]).
pub fn strtotime(a: &[Value]) -> Value {
    super::datetime::strtotime(a)
}

pub fn time(_: &[Value]) -> Value {
    Value::Int(now())
}

/// `mktime($hour, $minute, $second, $month, $day, $year)` in the site's zone.
pub fn mktime(a: &[Value]) -> Value {
    let z = zone();
    let local = now() + z;
    let (cy, cm, cd) = civil_from_days(local.div_euclid(86400));
    let secs = local.rem_euclid(86400);
    let g = |i: usize, dflt: i64| if a.len() > i { arg(a, i).int() } else { dflt };
    let (h, mi, s, mo, d, y) = (g(0, secs / 3600), g(1, secs % 3600 / 60), g(2, secs % 60), g(3, cm), g(4, cd), g(5, cy));
    // months past 12 or before 1 roll into years, as PHP's
    let y2 = y + (mo - 1).div_euclid(12);
    let m2 = (mo - 1).rem_euclid(12) + 1;
    Value::Int(days_from_civil(y2, m2, 1) * 86400 + (d - 1) * 86400 + h * 3600 + mi * 60 + s - z)
}

/// `checkdate($month, $day, $year)`.
pub fn checkdate(a: &[Value]) -> Value {
    let (m, d, y) = (arg(a, 0).int(), arg(a, 1).int(), arg(a, 2).int());
    let ok = (1..=12).contains(&m) && y >= 1 && d >= 1 && d <= [31, if leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(m - 1) as usize];
    Value::Bool(ok)
}

/// PHP's own function of a name (as a callback string names one), for `array_map('trim', ...)`.
/// One of PHP's functions here: one that cannot throw, or one that calls back and may.
#[derive(Clone, Copy)]
pub enum Fun {
    V(fn(&[Value]) -> Value),
    R(fn(&[Value]) -> rt::R),
}

impl Fun {
    pub fn call(self, a: &[Value]) -> rt::R {
        match self {
            Fun::V(f) => Ok(f(a)),
            Fun::R(f) => f(a),
        }
    }
}

/// PHP's functions here that call back (they may throw): `f::array_map(...)?`.
pub const CALLS_BACK: &[&str] = &["array_map", "array_filter", "array_reduce"];

pub fn by_name(name: &str) -> Option<Fun> {
    let name = name.trim_start_matches('\\').to_ascii_lowercase();
    if let Some(f) = by_name_r(&name) {
        return Some(Fun::R(f));
    }
    by_name_v(&name).map(Fun::V).or_else(|| more_v(&name).map(Fun::V))
}

/// Whether PHP's function of this name is here (the converter calls only these).
pub fn knows(name: &str) -> bool {
    by_name(name).is_some()
}

/// Whether it may throw (it calls back, or PHP 8 throws a ValueError from it): `f::x(...)?`.
pub fn throws(name: &str) -> bool {
    matches!(by_name(name), Some(Fun::R(_)))
}

fn by_name_r(name: &str) -> Option<fn(&[Value]) -> rt::R> {
    Some(match name {
        "array_map" => array_map,
        "array_filter" => array_filter,
        _ => return MORE_R.iter().find(|(n, ..)| *n == name).map(|(.., f)| *f),
    })
}

/// A row of PHP's functions kept in another module: its PHP name, its Rust path, the function.
pub type More<T> = (&'static str, &'static str, fn(&[Value]) -> T);

/// PHP's functions in the other modules (text.rs, hash.rs, file.rs, datetime.rs): its name, where
/// it is in Rust (what the converter writes), and the function. These may throw.
pub const MORE_R: &[More<rt::R>] = &[
    ("mb_ereg_replace", "mbregex::mb_ereg_replace", super::mbregex::mb_ereg_replace),
    ("mb_eregi_replace", "mbregex::mb_eregi_replace", super::mbregex::mb_eregi_replace),
    ("mb_split", "mbregex::mb_split", super::mbregex::mb_split),
    ("mb_ereg_match", "mbregex::mb_ereg_match", super::mbregex::mb_ereg_match),
    ("mb_ereg_search_init", "mbregex::mb_ereg_search_init", super::mbregex::mb_ereg_search_init),
    ("mb_ereg_search", "mbregex::mb_ereg_search", super::mbregex::mb_ereg_search),
    ("mb_ereg_search_pos", "mbregex::mb_ereg_search_pos", super::mbregex::mb_ereg_search_pos),
    ("mb_ereg_search_regs", "mbregex::mb_ereg_search_regs", super::mbregex::mb_ereg_search_regs),
    ("mb_ereg_search_setpos", "mbregex::mb_ereg_search_setpos", super::mbregex::mb_ereg_search_setpos),
    ("array_reduce", "text::array_reduce", super::text::array_reduce),
    ("flock", "proc::flock", super::proc::flock),
    ("ftruncate", "proc::ftruncate", super::proc::ftruncate),
    ("hash", "hash::hash", super::hash::hash),
    ("hash_hmac", "hash::hash_hmac", super::hash::hash_hmac),
    ("hash_file", "hash::hash_file", super::hash::hash_file),
    ("hash_equals", "hash::hash_equals", super::hash::hash_equals),
    ("random_bytes", "hash::random_bytes", super::hash::random_bytes),
    ("gzdeflate", "proc::gzdeflate", super::proc::gzdeflate),
    ("inflate_init", "proc::inflate_init", super::proc::inflate_init),
    ("inflate_add", "proc::inflate_add", super::proc::inflate_add),
    ("finfo_open", "image::finfo_open", super::image::finfo_open),
    ("finfo_buffer", "image::finfo_buffer", super::image::finfo_buffer),
    ("finfo_file", "image::finfo_file", super::image::finfo_file),
    ("gzcompress", "proc::gzcompress", super::proc::gzcompress),
    ("gzencode", "proc::gzencode", super::proc::gzencode),
    ("serialize", "serial::serialize", super::serial::serialize),
    ("random_int", "hash::random_int", super::hash::random_int),
    ("password_hash", "hash::password_hash", super::hash::password_hash),
    ("intdiv", "text::intdiv", super::text::intdiv),
    ("strncmp", "text::strncmp", super::text::strncmp),
    ("strncasecmp", "text::strncasecmp", super::text::strncasecmp),
    ("chunk_split", "text::chunk_split", super::text::chunk_split),
    ("str_split", "text::str_split", super::text::str_split),
    ("mb_str_split", "text::mb_str_split", super::text::mb_str_split),
    ("mb_convert_encoding", "text::mb_convert_encoding", super::text::mb_convert_encoding),
    ("wordwrap", "text::wordwrap", super::text::wordwrap),
    ("stripos", "text::stripos", super::text::stripos),
    ("substr_count", "text::substr_count", super::text::substr_count),
    ("version_compare", "text::version_compare", super::text::version_compare),
    ("base_convert", "text::base_convert", super::text::base_convert),
    ("pack", "text::pack", super::text::pack),
    ("unpack", "text::unpack", super::text::unpack),
];

/// The same, for those that cannot throw.
pub const MORE_V: &[More<Value>] = &[
    ("mb_regex_encoding", "mbregex::mb_regex_encoding", super::mbregex::mb_regex_encoding),
    ("mb_regex_set_options", "mbregex::mb_regex_set_options", super::mbregex::mb_regex_set_options),
    ("mb_ereg_search_getregs", "mbregex::mb_ereg_search_getregs", super::mbregex::mb_ereg_search_getregs),
    ("mb_ereg_search_getpos", "mbregex::mb_ereg_search_getpos", super::mbregex::mb_ereg_search_getpos),
    ("stream_set_blocking", "proc::stream_set_blocking", super::proc::stream_set_blocking),
    ("stream_set_write_buffer", "proc::stream_set_write_buffer", super::proc::stream_set_write_buffer),
    ("stream_get_meta_data", "proc::stream_get_meta_data", super::proc::stream_get_meta_data),
    ("ini_restore", "text::ini_restore", super::text::ini_restore),
    ("fopen", "proc::fopen", super::proc::fopen),
    ("fseek", "proc::fseek", super::proc::fseek),
    ("ftell", "proc::ftell", super::proc::ftell),
    ("rewind", "proc::rewind", super::proc::rewind),
    ("fflush", "proc::fflush", super::proc::fflush),
    ("getenv", "proc::getenv", super::proc::getenv),
    ("strtr", "text::strtr", super::text::strtr),
    ("hash_algos", "hash::hash_algos", super::hash::hash_algos),
    ("md5", "hash::md5", super::hash::md5),
    ("sha1", "hash::sha1_fn", super::hash::sha1_fn),
    ("md5_file", "hash::md5_file", super::hash::md5_file),
    ("sha1_file", "hash::sha1_file", super::hash::sha1_file),
    ("crc32", "hash::crc32_fn", super::hash::crc32_fn),
    ("mt_rand", "hash::mt_rand", super::hash::mt_rand),
    ("rand", "hash::mt_rand", super::hash::mt_rand),
    ("mt_getrandmax", "hash::getrandmax", super::hash::getrandmax),
    ("getrandmax", "hash::getrandmax", super::hash::getrandmax),
    ("lcg_value", "hash::lcg_value", super::hash::lcg_value),
    ("uniqid", "hash::uniqid", super::hash::uniqid),
    ("password_verify", "hash::password_verify", super::hash::password_verify),
    ("password_needs_rehash", "hash::password_needs_rehash", super::hash::password_needs_rehash),
    ("password_get_info", "hash::password_get_info", super::hash::password_get_info),
    ("file_exists", "file::file_exists", super::file::file_exists),
    ("is_file", "file::is_file", super::file::is_file),
    ("is_dir", "file::is_dir", super::file::is_dir),
    ("is_readable", "file::is_readable", super::file::is_readable),
    ("is_writable", "file::is_writable", super::file::is_writable),
    ("is_writeable", "file::is_writable", super::file::is_writable),
    ("file_get_contents", "file::file_get_contents", super::file::file_get_contents),
    ("file_put_contents", "file::file_put_contents", super::file::file_put_contents),
    ("file", "file::file", super::file::file),
    ("mkdir", "file::mkdir", super::file::mkdir),
    ("rmdir", "file::rmdir", super::file::rmdir),
    ("unlink", "file::unlink", super::file::unlink),
    ("rename", "file::rename", super::file::rename),
    ("copy", "file::copy", super::file::copy),
    ("touch", "file::touch", super::file::touch),
    ("filemtime", "file::filemtime", super::file::filemtime),
    ("filesize", "file::filesize", super::file::filesize),
    ("realpath", "file::realpath", super::file::realpath),
    ("scandir", "file::scandir", super::file::scandir),
    ("glob", "file::glob", super::file::glob),
    ("clearstatcache", "file::clearstatcache", super::file::clearstatcache),
    ("sys_get_temp_dir", "file::sys_get_temp_dir", super::file::sys_get_temp_dir),
    ("is_resource", "proc::is_resource", super::proc::is_resource),
    ("getmypid", "proc::getmypid", super::proc::getmypid),
    ("php_sapi_name", "sapi::php_sapi_name", super::sapi::php_sapi_name),
    ("gzinflate", "proc::gzinflate", super::proc::gzinflate),
    ("getimagesize", "image::getimagesize", super::image::getimagesize),
    ("getimagesizefromstring", "image::getimagesizefromstring", super::image::getimagesizefromstring),
    ("image_type_to_mime_type", "image::image_type_to_mime_type", super::image::image_type_to_mime_type),
    ("mime_content_type", "image::mime_content_type", super::image::mime_content_type),
    ("finfo_close", "image::finfo_close", super::image::finfo_close),
    ("gzuncompress", "proc::gzuncompress", super::proc::gzuncompress),
    ("gzdecode", "proc::gzdecode", super::proc::gzdecode),
    ("proc_close", "proc::proc_close", super::proc::proc_close),
    ("fclose", "proc::fclose", super::proc::fclose),
    ("stream_get_contents", "proc::stream_get_contents", super::proc::stream_get_contents),
    ("fread", "proc::fread", super::proc::fread),
    ("fgets", "proc::fgets", super::proc::fgets),
    ("feof", "proc::feof", super::proc::feof),
    ("fwrite", "proc::fwrite", super::proc::fwrite),
    ("fputs", "proc::fwrite", super::proc::fwrite),
    ("tempnam", "file::tempnam", super::file::tempnam),
    ("basename", "file::basename", super::file::basename),
    ("dirname", "file::dirname", super::file::dirname),
    ("pathinfo", "file::pathinfo", super::file::pathinfo),
    ("addcslashes", "text::addcslashes", super::text::addcslashes),
    ("addslashes", "text::addslashes", super::text::addslashes),
    ("stripslashes", "text::stripslashes", super::text::stripslashes),
    ("strcmp", "text::strcmp", super::text::strcmp),
    ("strcasecmp", "text::strcasecmp", super::text::strcasecmp),
    ("strnatcmp", "text::strnatcmp", super::text::strnatcmp),
    ("strnatcasecmp", "text::strnatcasecmp", super::text::strnatcasecmp),
    ("ord", "text::ord", super::text::ord),
    ("chr", "text::chr", super::text::chr),
    ("bin2hex", "text::bin2hex", super::text::bin2hex),
    ("hex2bin", "text::hex2bin", super::text::hex2bin),
    ("base64_encode", "text::base64_encode", super::text::base64_encode),
    ("base64_decode", "text::base64_decode", super::text::base64_decode),
    ("ucwords", "text::ucwords", super::text::ucwords),
    ("lcfirst", "text::lcfirst", super::text::lcfirst),
    ("substr_replace", "text::substr_replace", super::text::substr_replace),
    ("strtok", "text::strtok", super::text::strtok),
    ("str_getcsv", "text::str_getcsv", super::text::str_getcsv),
    ("vsprintf", "text::vsprintf", super::text::vsprintf),
    ("printf", "text::printf", super::text::printf),
    ("vprintf", "text::vprintf", super::text::vprintf),
    ("rawurldecode", "text::rawurldecode", super::text::rawurldecode),
    ("urldecode", "text::urldecode", super::text::urldecode),
    ("mb_strcut", "text::mb_strcut", super::text::mb_strcut),
    ("iconv", "text::iconv", super::text::iconv),
    ("mb_convert_case", "text::mb_convert_case", super::text::mb_convert_case),
    ("mb_internal_encoding", "text::mb_internal_encoding", super::text::mb_internal_encoding),
    ("ctype_digit", "text::ctype_digit", super::text::ctype_digit),
    ("ctype_alpha", "text::ctype_alpha", super::text::ctype_alpha),
    ("ctype_alnum", "text::ctype_alnum", super::text::ctype_alnum),
    ("ctype_upper", "text::ctype_upper", super::text::ctype_upper),
    ("ctype_lower", "text::ctype_lower", super::text::ctype_lower),
    ("ctype_space", "text::ctype_space", super::text::ctype_space),
    ("ctype_xdigit", "text::ctype_xdigit", super::text::ctype_xdigit),
    ("ctype_punct", "text::ctype_punct", super::text::ctype_punct),
    ("strrev", "text::strrev", super::text::strrev),
    ("strripos", "text::strripos", super::text::strripos),
    ("strstr", "text::strstr", super::text::strstr),
    ("stristr", "text::stristr", super::text::stristr),
    ("strrchr", "text::strrchr", super::text::strrchr),
    ("str_ireplace", "text::str_ireplace", super::text::str_ireplace),
    ("strip_tags", "text::strip_tags", super::text::strip_tags),
    ("str_word_count", "text::str_word_count", super::text::str_word_count),
    ("parse_url", "text::parse_url", super::text::parse_url),
    ("fmod", "text::fmod", super::text::fmod),
    ("sqrt", "text::sqrt", super::text::sqrt),
    ("pow", "text::pow", super::text::pow),
    ("pi", "text::pi", super::text::pi),
    ("log", "text::log", super::text::log),
    ("log10", "text::log10", super::text::log10),
    ("exp", "text::exp", super::text::exp),
    ("is_nan", "text::is_nan", super::text::is_nan),
    ("is_finite", "text::is_finite", super::text::is_finite),
    ("is_infinite", "text::is_infinite", super::text::is_infinite),
    ("hexdec", "text::hexdec", super::text::hexdec),
    ("octdec", "text::octdec", super::text::octdec),
    ("bindec", "text::bindec", super::text::bindec),
    ("dechex", "text::dechex", super::text::dechex),
    ("decoct", "text::decoct", super::text::decoct),
    ("decbin", "text::decbin", super::text::decbin),
    ("array_fill_keys", "text::array_fill_keys", super::text::array_fill_keys),
    ("array_pad", "text::array_pad", super::text::array_pad),
    ("array_intersect", "text::array_intersect", super::text::array_intersect),
    ("array_diff_assoc", "text::array_diff_assoc", super::text::array_diff_assoc),
    ("array_count_values", "text::array_count_values", super::text::array_count_values),
    ("array_product", "text::array_product", super::text::array_product),
    ("array_is_list", "text::array_is_list", super::text::array_is_list),
    ("var_export", "text::var_export", super::text::var_export),
    ("var_dump", "text::var_dump", super::text::var_dump),
    ("print_r", "text::print_r", super::text::print_r),
    ("filter_var", "text::filter_var", super::text::filter_var),
    ("microtime", "text::microtime", super::text::microtime),
    ("hrtime", "text::hrtime", super::text::hrtime),
    ("gmdate", "text::gmdate", super::text::gmdate),
    ("usleep", "text::usleep", super::text::usleep),
    ("sleep", "text::sleep", super::text::sleep),
    ("gethostname", "text::gethostname", super::text::gethostname),
    ("error_log", "text::error_log", super::text::error_log),
    ("trigger_error", "text::trigger_error", super::text::trigger_error),
    ("user_error", "text::trigger_error", super::text::trigger_error),
    ("ini_set", "text::ini_set", super::text::ini_set),
    ("ini_get", "text::ini_get", super::text::ini_get),
    ("error_reporting", "text::error_reporting", super::text::error_reporting),
    ("set_time_limit", "text::set_time_limit", super::text::set_time_limit),
    ("extension_loaded", "text::extension_loaded", super::text::extension_loaded),
    ("set_error_handler", "text::set_handler", super::text::set_handler),
    ("set_exception_handler", "sapi::set_exception_handler", super::sapi::set_exception_handler),
    ("restore_error_handler", "text::restore_handler", super::text::restore_handler),
    ("restore_exception_handler", "sapi::restore_exception_handler", super::sapi::restore_exception_handler),
    // a site converted from PHP: its request, answer and sessions (sapi.rs)
    ("unserialize", "serial::unserialize", super::serial::unserialize),
    ("header", "sapi::header", super::sapi::header),
    ("header_remove", "sapi::header_remove", super::sapi::header_remove),
    ("headers_list", "sapi::headers_list", super::sapi::headers_list),
    ("headers_sent", "sapi::headers_sent", super::sapi::headers_sent),
    ("http_response_code", "sapi::http_response_code", super::sapi::http_response_code),
    ("setcookie", "sapi::setcookie", super::sapi::setcookie),
    ("setrawcookie", "sapi::setrawcookie", super::sapi::setrawcookie),
    ("session_start", "sapi::session_start", super::sapi::session_start),
    ("session_status", "sapi::session_status", super::sapi::session_status),
    ("session_name", "sapi::session_name", super::sapi::session_name),
    ("session_id", "sapi::session_id", super::sapi::session_id),
    ("session_set_cookie_params", "sapi::session_set_cookie_params", super::sapi::session_set_cookie_params),
    ("session_get_cookie_params", "sapi::session_get_cookie_params", super::sapi::session_get_cookie_params),
    ("session_regenerate_id", "sapi::session_regenerate_id", super::sapi::session_regenerate_id),
    ("session_destroy", "sapi::session_destroy", super::sapi::session_destroy),
    ("session_unset", "sapi::session_unset", super::sapi::session_unset),
    ("session_write_close", "sapi::session_write_close", super::sapi::session_write_close),
    ("session_commit", "sapi::session_write_close", super::sapi::session_write_close),
    // a site converted from PHP has every class in phs's table before its first request
    // (php/include.rs): a loader is kept, as PHP keeps it, and has nothing left to load
    ("spl_autoload_register", "f::spl_autoload_register", spl_autoload_register),
    ("spl_autoload_unregister", "f::spl_autoload_unregister", spl_autoload_unregister),
    ("spl_autoload_functions", "f::spl_autoload_functions", spl_autoload_functions),
    ("session_abort", "sapi::session_abort", super::sapi::session_abort),
    ("date_default_timezone_set", "text::date_default_timezone_set", super::text::date_default_timezone_set),
    ("date_default_timezone_get", "text::date_default_timezone_get", super::text::date_default_timezone_get),
    ("date_create", "datetime::date_create", super::datetime::date_create),
];

fn more_v(name: &str) -> Option<fn(&[Value]) -> Value> {
    MORE_V.iter().find(|(n, ..)| *n == name).map(|(.., f)| *f)
}

/// Where PHP's function of this name is in Rust: `f::strlen`, `text::addcslashes`...
pub fn rust_path(name: &str) -> Option<String> {
    let name = name.trim_start_matches('\\').to_ascii_lowercase();
    if let Some((_, p, _)) = MORE_R.iter().find(|(n, ..)| *n == name) {
        return Some(p.to_string());
    }
    if let Some((_, p, _)) = MORE_V.iter().find(|(n, ..)| *n == name) {
        return Some(p.to_string());
    }
    NAMES.contains(&name.as_str()).then(|| format!("f::{name}"))
}


fn by_name_v(name: &str) -> Option<fn(&[Value]) -> Value> {
    let name = name.trim_start_matches('\\').to_ascii_lowercase();
    Some(match name.as_str() {
        "htmlspecialchars" => htmlspecialchars,
        "htmlspecialchars_decode" => htmlspecialchars_decode,
        "nl2br" => nl2br,
        "json_encode" => json_encode,
        "json_decode" => json_decode,
        "number_format" => number_format,
        "round" => round,
        "ceil" => ceil,
        "floor" => floor,
        "abs" => abs,
        "intval" => intval,
        "floatval" | "doubleval" => floatval,
        "strval" => strval,
        "boolval" => boolval,
        "max" => max,
        "min" => min,
        "array_sum" => array_sum,
        "strlen" => strlen,
        "mb_strlen" => mb_strlen,
        "trim" => trim,
        "rtrim" | "chop" => rtrim,
        "ltrim" => ltrim,
        "strtoupper" => strtoupper,
        "strtolower" => strtolower,
        "mb_strtolower" => mb_strtolower,
        "mb_strtoupper" => mb_strtoupper,
        "ucfirst" => ucfirst,
        "substr" => substr,
        "mb_substr" => mb_substr,
        "mb_strimwidth" => mb_strimwidth,
        "mb_strwidth" => mb_strwidth,
        "strpos" => strpos,
        "strrpos" => strrpos,
        "str_contains" => str_contains,
        "str_starts_with" => str_starts_with,
        "str_ends_with" => str_ends_with,
        "str_replace" => str_replace,
        "str_pad" => str_pad,
        "str_repeat" => str_repeat,
        "explode" => explode,
        "implode" => implode,
        "join" => join,
        "rawurlencode" => rawurlencode,
        "urlencode" => urlencode,
        "http_build_query" => http_build_query,
        "sprintf" => sprintf,
        "is_array" => is_array,
        "is_string" => is_string,
        "is_int" | "is_integer" | "is_long" => is_int,
        "is_float" | "is_double" => is_float,
        "is_bool" => is_bool,
        "is_null" => is_null,
        "is_numeric" => is_numeric,
        "is_scalar" => is_scalar,
        "is_callable" => is_callable,
        "count" => count,
        "sizeof" => sizeof,
        "array_keys" => array_keys,
        "array_values" => array_values,
        "array_reverse" => array_reverse,
        "array_merge" => array_merge,
        "array_replace" => array_replace,
        "array_combine" => array_combine,
        "array_flip" => array_flip,
        "array_column" => array_column,
        "in_array" => in_array,
        "array_search" => array_search,
        "array_key_exists" | "key_exists" => array_key_exists,
        "array_key_first" => array_key_first,
        "array_key_last" => array_key_last,
        "array_slice" => array_slice,
        "array_chunk" => array_chunk,
        "array_unique" => array_unique,
        "array_diff_key" => array_diff_key,
        "array_diff" => array_diff,
        "array_intersect_key" => array_intersect_key,
        "array_intersect_assoc" => array_intersect_assoc,
        "array_unshift" => array_unshift,
        "array_fill" => array_fill,
        "range" => range,
        "date" => date,
        "strtotime" => strtotime,
        "time" => time,
        "mktime" => mktime,
        "checkdate" => checkdate,
        _ => return None,
    })
}

/// The names [`by_name`] knows (the converter calls only these; another is a place to look at).
pub const NAMES: &[&str] = &[
    "htmlspecialchars", "htmlspecialchars_decode", "nl2br", "json_encode", "json_decode", "number_format", "round", "ceil", "floor", "abs", "intval", "floatval", "doubleval", "strval", "boolval", "max", "min", "array_sum", "strlen", "mb_strlen", "trim", "rtrim", "chop", "ltrim", "strtoupper", "strtolower", "mb_strtolower", "mb_strtoupper", "ucfirst", "substr", "mb_substr", "mb_strimwidth", "mb_strwidth", "strpos", "strrpos", "str_contains", "str_starts_with", "str_ends_with", "str_replace", "str_pad", "str_repeat", "explode", "implode", "join", "rawurlencode", "urlencode", "http_build_query", "sprintf", "is_array", "is_string", "is_int", "is_integer", "is_long", "is_float", "is_double", "is_bool", "is_null", "is_numeric", "is_scalar", "is_callable", "count", "sizeof", "array_map", "array_filter", "array_keys", "array_values", "array_reverse", "array_merge", "array_replace", "array_combine", "array_flip", "array_column", "in_array", "array_search", "array_key_exists", "key_exists", "array_key_first", "array_key_last", "array_slice", "array_chunk", "array_unique", "array_diff_key", "array_diff", "array_intersect_key", "array_intersect_assoc", "array_unshift", "array_fill", "range", "date", "strtotime", "time", "mktime", "checkdate",
];

thread_local! {
    static LOADERS: std::cell::RefCell<Vec<Value>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `spl_autoload_register($f)`: kept (`spl_autoload_functions`), never needed: every class of a
/// converted site is known before its first request.
pub fn spl_autoload_register(a: &[Value]) -> Value {
    if let Some(f) = a.first().filter(|f| !f.is_null()) {
        LOADERS.with(|l| l.borrow_mut().push(f.clone()));
    }
    Value::Bool(true)
}

pub fn spl_autoload_unregister(a: &[Value]) -> Value {
    let f = arg(a, 0);
    LOADERS.with(|l| {
        let mut l = l.borrow_mut();
        let before = l.len();
        l.retain(|x| !x.same(&f));
        Value::Bool(l.len() != before)
    })
}

pub fn spl_autoload_functions(_: &[Value]) -> Value {
    Value::from(Array::from_values(LOADERS.with(|l| l.borrow().clone())))
}
