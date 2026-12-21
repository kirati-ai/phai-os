//! More of PHP's own functions, as PHP 8.2's manual says (each checked against php 8.2 by
//! tests/php_more.rs): strings as bytes (`addcslashes`, `strcmp`, `ord`, `bin2hex`, `base64_*`,
//! `pack`/`unpack`, `str_getcsv`, `mb_convert_encoding` with Thai's TIS-620...), numbers
//! (`intdiv`, `hexdec`...), arrays (`array_pad`, `array_intersect`...), and what a site asks of
//! PHP itself (`filter_var`, `var_export`, `version_compare`, `parse_url`, `microtime`,
//! `ini_set`, `error_log`, `date_default_timezone_set`...).

use std::cell::RefCell;

use super::rt::{self, R};
use super::{Array, Key, Value, NULL};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

fn has(a: &[Value], i: usize) -> bool {
    a.get(i).is_some_and(|v| !v.is_null())
}

fn s(a: &[Value], i: usize) -> String {
    arg(a, i).string()
}

fn b(a: &[Value], i: usize) -> Vec<u8> {
    arg(a, i).bytes().into_owned()
}

fn sign(o: std::cmp::Ordering) -> Value {
    Value::Int(o as i64)
}

// ---- strings ------------------------------------------------------------------------------

/// The bytes a character list names (`"a..z"` a range), as addcslashes and trim read one.
fn char_set(list: &[u8]) -> [bool; 256] {
    let mut set = [false; 256];
    let mut i = 0;
    while i < list.len() {
        if i + 3 < list.len() && list[i + 1] == b'.' && list[i + 2] == b'.' && list[i] <= list[i + 3] {
            for c in list[i]..=list[i + 3] {
                set[c as usize] = true;
            }
            i += 4;
        } else {
            set[list[i] as usize] = true;
            i += 1;
        }
    }
    set
}

/// `addcslashes($string, $characters)`.
pub fn addcslashes(a: &[Value]) -> Value {
    let set = char_set(&b(a, 1));
    let mut out = Vec::new();
    for c in b(a, 0) {
        if !set[c as usize] {
            out.push(c);
            continue;
        }
        out.push(b'\\');
        match c {
            b'\n' => out.push(b'n'),
            b'\t' => out.push(b't'),
            b'\r' => out.push(b'r'),
            7 => out.push(b'a'),
            11 => out.push(b'v'),
            8 => out.push(b'b'),
            12 => out.push(b'f'),
            c if !(32..=126).contains(&c) => out.extend_from_slice(format!("{c:03o}").as_bytes()),
            c => out.push(c),
        }
    }
    Value::from_bytes(out)
}

/// `addslashes($string)`: `'`, `"`, `\` and NUL.
pub fn addslashes(a: &[Value]) -> Value {
    let mut out = Vec::new();
    for c in b(a, 0) {
        match c {
            b'\'' | b'"' | b'\\' => out.extend_from_slice(&[b'\\', c]),
            0 => out.extend_from_slice(b"\\0"),
            c => out.push(c),
        }
    }
    Value::from_bytes(out)
}

/// `stripslashes($string)`.
pub fn stripslashes(a: &[Value]) -> Value {
    let t = b(a, 0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if t[i] == b'\\' {
            if let Some(&n) = t.get(i + 1) {
                out.push(if n == b'0' { 0 } else { n });
            }
            i += 2;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    Value::from_bytes(out)
}

/// `strtr($string, $from, $to)`: each byte of `$from` made the byte at its place in `$to` (the
/// shorter of the two counts); `strtr($string, $replace_pairs)`: at each place the longest key that
/// is there is replaced, and what was put in is not looked at again (empty keys are skipped).
/// Keys are kept by their first byte, so a long list costs no more per place than its keys there.
pub fn strtr(a: &[Value]) -> Value {
    let s = b(a, 0);
    if a.len() >= 3 {
        let (from, to) = (b(a, 1), b(a, 2));
        let n = from.len().min(to.len());
        if n == 0 {
            return Value::from_bytes(s);
        }
        let mut map: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in 0..n {
            map[from[i] as usize] = to[i];
        }
        return Value::from_bytes(s.iter().map(|&c| map[c as usize]).collect());
    }
    let Value::Array(pairs) = arg(a, 1) else {
        return Value::from_bytes(s);
    };
    let mut by_first: std::collections::HashMap<u8, Vec<(Vec<u8>, Vec<u8>)>> = std::collections::HashMap::new();
    for (k, v) in pairs.iter() {
        let key = Value::from(k.clone()).bytes().into_owned();
        if key.is_empty() {
            continue;
        }
        by_first.entry(key[0]).or_default().push((key, v.bytes().into_owned()));
    }
    if by_first.is_empty() {
        return Value::from_bytes(s);
    }
    for list in by_first.values_mut() {
        // the longest first; one key given twice ("1" and 1 are one key in PHP's array already)
        list.sort_by(|x, y| y.0.len().cmp(&x.0.len()));
    }
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        match by_first.get(&s[i]).and_then(|l| l.iter().find(|(k, _)| s[i..].starts_with(k))) {
            Some((k, v)) => {
                out.extend_from_slice(v);
                i += k.len();
            }
            None => {
                out.push(s[i]);
                i += 1;
            }
        }
    }
    Value::from_bytes(out)
}

/// `strcmp`: -1, 0 or 1 (PHP 8.2), by bytes.
pub fn strcmp(a: &[Value]) -> Value {
    sign(b(a, 0).cmp(&b(a, 1)))
}

pub fn strcasecmp(a: &[Value]) -> Value {
    Value::Int(casecmp(&b(a, 0), &b(a, 1)))
}

/// PHP's case-blind comparison: the difference of the first two bytes (lowercased) that differ,
/// else -1, 0 or 1 by the lengths.
fn casecmp(x: &[u8], y: &[u8]) -> i64 {
    for (c, d) in x.iter().zip(y) {
        let (c, d) = (c.to_ascii_lowercase(), d.to_ascii_lowercase());
        if c != d {
            return c as i64 - d as i64;
        }
    }
    x.len().cmp(&y.len()) as i64
}

fn n_of(a: &[Value], f: &str) -> Result<usize, rt::Throw> {
    let n = arg(a, 2).int();
    if n < 0 {
        return Err(rt::error("ValueError", &format!("{f}(): Argument #3 ($length) must be greater than or equal to 0")));
    }
    Ok(n as usize)
}

pub fn strncmp(a: &[Value]) -> R {
    let n = n_of(a, "strncmp")?;
    let (x, y) = (b(a, 0), b(a, 1));
    Ok(sign(x[..n.min(x.len())].cmp(&y[..n.min(y.len())])))
}

pub fn strncasecmp(a: &[Value]) -> R {
    let n = n_of(a, "strncasecmp")?;
    let (x, y) = (b(a, 0), b(a, 1));
    Ok(Value::Int(casecmp(&x[..n.min(x.len())], &y[..n.min(y.len())])))
}

/// Natural order ("img12" after "img10"), as strnatcmp: runs of digits by their value.
pub fn natural(x: &[u8], y: &[u8], fold: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (mut i, mut j) = (0, 0);
    // leading spaces are not counted
    while i < x.len() && x[i].is_ascii_whitespace() {
        i += 1;
    }
    while j < y.len() && y[j].is_ascii_whitespace() {
        j += 1;
    }
    loop {
        match (x.get(i), y.get(j)) {
            (None, None) => return Equal,
            (None, Some(_)) => return Less,
            (Some(_), None) => return Greater,
            (Some(a), Some(b)) if a.is_ascii_digit() && b.is_ascii_digit() => {
                let si = i;
                while i < x.len() && x[i].is_ascii_digit() {
                    i += 1;
                }
                let sj = j;
                while j < y.len() && y[j].is_ascii_digit() {
                    j += 1;
                }
                let (na, nb) = (&x[si..i], &y[sj..j]);
                // a run starting with 0 compares as a fraction (left aligned), as PHP's
                let o = if na[0] == b'0' || nb[0] == b'0' {
                    na.cmp(nb)
                } else {
                    let ta = na;
                    let tb = nb;
                    ta.len().cmp(&tb.len()).then(ta.cmp(tb))
                };
                if o != Equal {
                    return o;
                }
            }
            (Some(&a), Some(&b)) => {
                let (a, b) = if fold { (a.to_ascii_lowercase(), b.to_ascii_lowercase()) } else { (a, b) };
                if a != b {
                    return a.cmp(&b);
                }
                i += 1;
                j += 1;
            }
        }
    }
}

pub fn strnatcmp(a: &[Value]) -> Value {
    sign(natural(&b(a, 0), &b(a, 1), false))
}

pub fn strnatcasecmp(a: &[Value]) -> Value {
    sign(natural(&b(a, 0), &b(a, 1), true))
}

/// `ord($s)`: its first byte.
pub fn ord(a: &[Value]) -> Value {
    Value::Int(b(a, 0).first().copied().unwrap_or(0) as i64)
}

/// `chr($n)`: the byte `$n` mod 256.
pub fn chr(a: &[Value]) -> Value {
    Value::from_bytes(vec![arg(a, 0).int().rem_euclid(256) as u8])
}

pub fn bin2hex(a: &[Value]) -> Value {
    Value::from(phai_crypto::hex(&b(a, 0)))
}

/// `hex2bin($s)`: false (and PHP's warning) for an odd length or a character that is not hex.
pub fn hex2bin(a: &[Value]) -> Value {
    let t = b(a, 0);
    if !t.len().is_multiple_of(2) {
        eprintln!("PHP Warning: hex2bin(): Hexadecimal input string must have an even length");
        return Value::Bool(false);
    }
    let mut out = Vec::with_capacity(t.len() / 2);
    for p in t.as_chunks::<2>().0 {
        match (char::from(p[0]).to_digit(16), char::from(p[1]).to_digit(16)) {
            (Some(h), Some(l)) => out.push((h * 16 + l) as u8),
            _ => {
                eprintln!("PHP Warning: hex2bin(): Input string must be hexadecimal string");
                return Value::Bool(false);
            }
        }
    }
    Value::from_bytes(out)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn base64_encode(a: &[Value]) -> Value {
    Value::from(base64(&b(a, 0)))
}

/// `base64_decode($s, $strict = false)`: not strict, what is not base64 is passed over; strict,
/// it makes the answer false (white space is passed over in both, as PHP's).
pub fn base64_decode(a: &[Value]) -> Value {
    let strict = arg(a, 1).truthy();
    let mut bits = 0u32;
    let mut n = 0;
    let mut count = 0usize;
    let mut pad = 0usize;
    let mut out = Vec::new();
    for c in b(a, 0) {
        if c == b'=' {
            pad += 1;
            continue;
        }
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ if strict => return Value::Bool(false),
            _ => continue,
        };
        if strict && pad > 0 {
            return Value::Bool(false);
        }
        bits = bits << 6 | v as u32;
        n += 6;
        count += 1;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    if strict && (count % 4 == 1 || (pad > 0 && (pad > 2 || !(count + pad).is_multiple_of(4)))) {
        return Value::Bool(false);
    }
    Value::from_bytes(out)
}

/// `chunk_split($string, $length = 76, $separator = "\r\n")`: the separator after every piece.
pub fn chunk_split(a: &[Value]) -> R {
    let len = if a.len() > 1 { arg(a, 1).int() } else { 76 };
    if len < 1 {
        return Err(rt::error("ValueError", "chunk_split(): Argument #2 ($length) must be greater than 0"));
    }
    let end = if a.len() > 2 { b(a, 2) } else { b"\r\n".to_vec() };
    let mut out = Vec::new();
    for c in b(a, 0).chunks(len as usize) {
        out.extend_from_slice(c);
        out.extend_from_slice(&end);
    }
    Ok(Value::from_bytes(out))
}

/// `str_split($string, $length = 1)`: in bytes; an empty string gives [] (PHP 8.2).
pub fn str_split(a: &[Value]) -> R {
    let len = if a.len() > 1 { arg(a, 1).int() } else { 1 };
    if len < 1 {
        return Err(rt::error("ValueError", "str_split(): Argument #2 ($length) must be greater than 0"));
    }
    Ok(Value::from(Array::from_values(b(a, 0).chunks(len as usize).map(|c| Value::from_bytes(c.to_vec())))))
}

/// `mb_str_split($string, $length = 1)`: in characters.
pub fn mb_str_split(a: &[Value]) -> R {
    let len = if a.len() > 1 { arg(a, 1).int() } else { 1 };
    if len < 1 {
        return Err(rt::error("ValueError", "mb_str_split(): Argument #2 ($length) must be greater than 0"));
    }
    let chars: Vec<char> = s(a, 0).chars().collect();
    Ok(Value::from(Array::from_values(chars.chunks(len as usize).map(|c| Value::from(c.iter().collect::<String>())))))
}

/// `ucwords($string, $separators = " \t\r\n\f\v")`.
pub fn ucwords(a: &[Value]) -> Value {
    let seps = if a.len() > 1 { b(a, 1) } else { b" \t\r\n\x0c\x0b".to_vec() };
    let set = char_set(&seps);
    let mut t = b(a, 0);
    let mut start = true;
    for c in t.iter_mut() {
        if start {
            *c = c.to_ascii_uppercase();
        }
        start = set[*c as usize];
    }
    Value::from_bytes(t)
}

pub fn lcfirst(a: &[Value]) -> Value {
    let mut t = b(a, 0);
    if let Some(c) = t.first_mut() {
        *c = c.to_ascii_lowercase();
    }
    Value::from_bytes(t)
}

/// `substr_replace($string, $replace, $offset, $length = null)` (strings; an array of strings
/// each the same way).
pub fn substr_replace(a: &[Value]) -> Value {
    if let Value::Array(items) = arg(a, 0) {
        let mut out = Array::new();
        for (k, v) in items.iter() {
            let mut x = a.to_vec();
            x[0] = v.clone();
            out.set(k.clone(), substr_replace(&x));
        }
        return Value::from(out);
    }
    let t = b(a, 0);
    let len = t.len() as i64;
    let off = arg(a, 2).int();
    let st = if off < 0 { (len + off).max(0) } else { off.min(len) } as usize;
    let end = match a.get(3).filter(|v| !v.is_null()) {
        None => t.len(),
        Some(l) => {
            let l = l.int();
            if l < 0 { ((len + l).max(st as i64)) as usize } else { (st as i64 + l).min(len) as usize }
        }
    };
    let mut out = t[..st].to_vec();
    out.extend_from_slice(&b(a, 1));
    out.extend_from_slice(&t[end.max(st)..]);
    Value::from_bytes(out)
}

thread_local! {
    static TOK: RefCell<(Vec<u8>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

/// `strtok($string, $token)`, then `strtok($token)` for the next piece.
pub fn strtok(a: &[Value]) -> Value {
    let delims = if a.len() >= 2 {
        TOK.with(|t| *t.borrow_mut() = (b(a, 0), 0));
        b(a, 1)
    } else {
        b(a, 0)
    };
    let set = char_set_plain(&delims);
    TOK.with(|t| {
        let mut t = t.borrow_mut();
        let (text, pos) = &mut *t;
        while *pos < text.len() && set[text[*pos] as usize] {
            *pos += 1;
        }
        if *pos >= text.len() {
            return Value::Bool(false);
        }
        let st = *pos;
        while *pos < text.len() && !set[text[*pos] as usize] {
            *pos += 1;
        }
        let piece = text[st..*pos].to_vec();
        if *pos < text.len() {
            *pos += 1;
        }
        Value::from_bytes(piece)
    })
}

fn char_set_plain(list: &[u8]) -> [bool; 256] {
    let mut set = [false; 256];
    for &c in list {
        set[c as usize] = true;
    }
    set
}

/// `str_getcsv($string, $separator = ",", $enclosure = "\"", $escape = "\\")`: one line's fields.
pub fn str_getcsv(a: &[Value]) -> Value {
    let t = b(a, 0);
    let sep = if has(a, 1) { b(a, 1).first().copied().unwrap_or(b',') } else { b',' };
    let enc = if has(a, 2) { b(a, 2).first().copied().unwrap_or(b'"') } else { b'"' };
    let esc = if a.len() > 3 { b(a, 3).first().copied() } else { Some(b'\\') };
    let mut out = Array::new();
    if t.is_empty() {
        out.push(NULL);
        return Value::from(out);
    }
    // a line's end is not part of the last field
    let t = t.strip_suffix(b"\r\n").or_else(|| t.strip_suffix(b"\n")).unwrap_or(&t).to_vec();
    let mut i = 0;
    loop {
        let mut field = Vec::new();
        // spaces before an enclosure are passed over
        let mut k = i;
        while k < t.len() && (t[k] == b' ' || t[k] == b'\t') && t[k] != sep {
            k += 1;
        }
        if k < t.len() && t[k] == enc {
            i = k + 1;
            loop {
                if i >= t.len() {
                    break;
                }
                let c = t[i];
                if Some(c) == esc && esc != Some(enc) && i + 1 < t.len() {
                    field.push(c);
                    field.push(t[i + 1]);
                    i += 2;
                } else if c == enc {
                    if t.get(i + 1) == Some(&enc) {
                        field.push(enc);
                        i += 2;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    field.push(c);
                    i += 1;
                }
            }
            // what follows the enclosure up to the separator is kept
            while i < t.len() && t[i] != sep {
                field.push(t[i]);
                i += 1;
            }
        } else {
            while i < t.len() && t[i] != sep {
                field.push(t[i]);
                i += 1;
            }
        }
        out.push(Value::from_bytes(field));
        if i >= t.len() {
            break;
        }
        i += 1; // the separator
        if i == t.len() {
            out.push(Value::from(""));
            break;
        }
    }
    Value::from(out)
}

/// `vsprintf($format, $values)`.
pub fn vsprintf(a: &[Value]) -> Value {
    let mut x = vec![arg(a, 0)];
    x.extend(arg(a, 1).values());
    super::f::sprintf(&x)
}

/// `printf($format, ...)`: written out; its length.
pub fn printf(a: &[Value]) -> Value {
    let t = super::f::sprintf(a);
    rt::echo(&t);
    Value::Int(t.bytes().len() as i64)
}

/// `vprintf($format, $values)`.
pub fn vprintf(a: &[Value]) -> Value {
    let t = vsprintf(a);
    rt::echo(&t);
    Value::Int(t.bytes().len() as i64)
}

/// `rawurldecode($s)`: `%XX` as its byte.
pub fn rawurldecode(a: &[Value]) -> Value {
    Value::from_bytes(url_decode(&b(a, 0), false))
}

/// `urldecode($s)`: and `+` as a space.
pub fn urldecode(a: &[Value]) -> Value {
    Value::from_bytes(url_decode(&b(a, 0), true))
}

pub fn url_decode(t: &[u8], plus: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        match t[i] {
            b'+' if plus => out.push(b' '),
            b'%' if i + 2 < t.len() => {
                match (char::from(t[i + 1]).to_digit(16), char::from(t[i + 2]).to_digit(16)) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 3;
                        continue;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// `mb_strcut($string, $start, $length = null)`: bytes, cut only where a character starts.
pub fn mb_strcut(a: &[Value]) -> Value {
    let t = s(a, 0);
    let len = t.len() as i64;
    let st = arg(a, 1).int();
    let mut st = if st < 0 { (len + st).max(0) } else { st.min(len) } as usize;
    while st > 0 && !t.is_char_boundary(st) {
        st -= 1;
    }
    let mut end = match a.get(2).filter(|v| !v.is_null()) {
        None => t.len(),
        Some(l) => {
            let l = l.int();
            if l < 0 { (len + l).max(st as i64) as usize } else { (st + l as usize).min(t.len()) }
        }
    };
    while end > st && !t.is_char_boundary(end) {
        end -= 1;
    }
    Value::from(t[st..end].to_string())
}

/// Windows-874's bytes 0x80..0x9F (TIS-620 has none there).
const CP874_HIGH: [(u8, char); 9] = [(0x80, '€'), (0x85, '…'), (0x91, '\u{2018}'), (0x92, '\u{2019}'), (0x93, '\u{201C}'), (0x94, '\u{201D}'), (0x95, '•'), (0x96, '–'), (0x97, '—')];

/// An encoding's name as PHP takes it (case and `-`/`_` aside).
fn encoding(name: &str) -> Option<&'static str> {
    let n: String = name.split("//").next().unwrap_or("").chars().filter(|c| *c != '-' && *c != '_').collect::<String>().to_ascii_uppercase();
    Some(match n.as_str() {
        "UTF8" => "UTF-8",
        "UTF16" | "UTF16BE" | "UCS2" | "UCS2BE" => "UTF-16BE",
        "UTF16LE" | "UCS2LE" => "UTF-16LE",
        "ISO88591" | "LATIN1" => "ISO-8859-1",
        "ASCII" | "USASCII" => "ASCII",
        "TIS620" | "ISO885911" => "TIS-620",
        "WINDOWS874" | "CP874" => "Windows-874",
        _ => return None,
    })
}

fn decode(enc: &str, t: &[u8]) -> Vec<char> {
    match enc {
        "UTF-8" => String::from_utf8_lossy(t).chars().map(|c| if c == '\u{FFFD}' { '?' } else { c }).collect(),
        "UTF-16BE" | "UTF-16LE" => {
            let units: Vec<u16> = t.as_chunks::<2>().0.iter().map(|p| if enc == "UTF-16BE" { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) }).collect();
            char::decode_utf16(units).map(|r| r.unwrap_or('?')).collect()
        }
        "ISO-8859-1" => t.iter().map(|&c| c as char).collect(),
        "ASCII" => t.iter().map(|&c| if c < 0x80 { c as char } else { '?' }).collect(),
        _ => t
            .iter()
            .map(|&c| match c {
                0..=0x7F => c as char,
                0xA1..=0xDA | 0xDF..=0xFB => char::from_u32(c as u32 + 0x0D60).unwrap_or('?'),
                0xA0 if enc == "Windows-874" => '\u{A0}',
                _ => CP874_HIGH.iter().find(|(b, _)| *b == c && enc == "Windows-874").map_or('?', |(_, ch)| *ch),
            })
            .collect(),
    }
}

fn encode(enc: &str, chars: &[char]) -> Vec<u8> {
    let mut out = Vec::new();
    for &c in chars {
        match enc {
            "UTF-8" => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            "UTF-16BE" | "UTF-16LE" => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.extend_from_slice(&if enc == "UTF-16BE" { u.to_be_bytes() } else { u.to_le_bytes() });
                }
            }
            "ISO-8859-1" => out.push(if (c as u32) < 0x100 { c as u8 } else { b'?' }),
            "ASCII" => out.push(if c.is_ascii() { c as u8 } else { b'?' }),
            _ => out.push(match c as u32 {
                0..=0x7F => c as u8,
                0x0E01..=0x0E3A | 0x0E3F..=0x0E5B => (c as u32 - 0x0D60) as u8,
                0xA0 if enc == "Windows-874" => 0xA0,
                _ => CP874_HIGH.iter().find(|(_, ch)| *ch == c && enc == "Windows-874").map_or(b'?', |(b, _)| *b),
            }),
        }
    }
    out
}

/// `mb_convert_encoding($string, $to, $from = "UTF-8")`: UTF-8, UTF-16 (BE, LE), ISO-8859-1,
/// ASCII, and Thai's TIS-620 and Windows-874.
pub fn mb_convert_encoding(a: &[Value]) -> R {
    // mbstring has no Thai single-byte encodings (iconv has them)
    let encoding = |n: &str| encoding(n).filter(|e| !matches!(*e, "TIS-620" | "Windows-874"));
    let to = encoding(&s(a, 1)).ok_or_else(|| rt::error("ValueError", &format!("mb_convert_encoding(): Argument #2 ($to_encoding) must be a valid encoding, \"{}\" given", s(a, 1))))?;
    let from_name = if has(a, 2) { s(a, 2) } else { "UTF-8".into() };
    let from_name = from_name.split(',').next().unwrap_or("UTF-8").trim().to_string();
    let from = encoding(&from_name).ok_or_else(|| rt::error("ValueError", &format!("mb_convert_encoding(): Argument #3 ($from_encoding) contains invalid encoding \"{from_name}\"")))?;
    if let Value::Array(items) = arg(a, 0) {
        let mut out = Array::new();
        for (k, v) in items.iter() {
            out.set(k.clone(), mb_convert_encoding(&[v.clone(), arg(a, 1), arg(a, 2)])?);
        }
        return Ok(Value::from(out));
    }
    Ok(Value::from_bytes(encode(to, &decode(from, &b(a, 0)))))
}

/// `iconv($from, $to, $string)`: as mb_convert_encoding (`//IGNORE` leaves out what the target
/// cannot hold; `//TRANSLIT` writes `?`).
pub fn iconv(a: &[Value]) -> Value {
    let (Some(from), Some(to)) = (encoding(&s(a, 0)), encoding(&s(a, 1))) else { return Value::Bool(false) };
    let chars = decode(from, &b(a, 2));
    let ignore = s(a, 1).to_ascii_uppercase().contains("//IGNORE");
    let chars: Vec<char> = if ignore { chars.into_iter().filter(|c| encode(to, &[*c]) != b"?" || *c == '?').collect() } else { chars };
    Value::from_bytes(encode(to, &chars))
}

/// `mb_convert_case($string, $mode)`: MB_CASE_UPPER 0, MB_CASE_LOWER 1, MB_CASE_TITLE 2.
pub fn mb_convert_case(a: &[Value]) -> Value {
    let t = s(a, 0);
    Value::from(match arg(a, 1).int() {
        0 | 4 => t.to_uppercase(),
        1 | 5 => t.to_lowercase(),
        _ => {
            let mut out = String::new();
            let mut start = true;
            for c in t.chars() {
                if start {
                    out.extend(c.to_uppercase());
                } else {
                    out.extend(c.to_lowercase());
                }
                start = !(c.is_alphanumeric() || c == '\'');
            }
            out
        }
    })
}

pub fn mb_internal_encoding(a: &[Value]) -> Value {
    if a.is_empty() {
        Value::from("UTF-8")
    } else {
        Value::Bool(encoding(&s(a, 0)) == Some("UTF-8"))
    }
}

fn ctype(a: &[Value], f: fn(u8) -> bool) -> Value {
    let t = match arg(a, 0) {
        Value::Int(n) if (-128..=255).contains(&n) => vec![n.rem_euclid(256) as u8],
        Value::Int(n) => n.to_string().into_bytes(),
        v @ (Value::Str(_) | Value::Bytes(_)) => v.bytes().into_owned(),
        _ => return Value::Bool(false),
    };
    Value::Bool(!t.is_empty() && t.iter().all(|&c| f(c)))
}

pub fn ctype_digit(a: &[Value]) -> Value {
    ctype(a, |c| c.is_ascii_digit())
}
pub fn ctype_alpha(a: &[Value]) -> Value {
    ctype(a, |c| c.is_ascii_alphabetic())
}
pub fn ctype_alnum(a: &[Value]) -> Value {
    ctype(a, |c| c.is_ascii_alphanumeric())
}
pub fn ctype_upper(a: &[Value]) -> Value {
    ctype(a, |c| c.is_ascii_uppercase())
}
pub fn ctype_lower(a: &[Value]) -> Value {
    ctype(a, |c| c.is_ascii_lowercase())
}
pub fn ctype_space(a: &[Value]) -> Value {
    ctype(a, |c| matches!(c, b' ' | 9..=13))
}
pub fn ctype_xdigit(a: &[Value]) -> Value {
    ctype(a, |c| c.is_ascii_hexdigit())
}
pub fn ctype_punct(a: &[Value]) -> Value {
    ctype(a, |c| c.is_ascii_punctuation())
}

/// `wordwrap($string, $width = 75, $break = "\n", $cut_long_words = false)`, PHP's way.
pub fn wordwrap(a: &[Value]) -> R {
    let t = b(a, 0);
    let width = if a.len() > 1 { arg(a, 1).int() } else { 75 };
    let brk = if a.len() > 2 { b(a, 2) } else { b"\n".to_vec() };
    let cut = arg(a, 3).truthy();
    if brk.is_empty() {
        return Err(rt::error("ValueError", "wordwrap(): Argument #3 ($break) cannot be empty"));
    }
    if width == 0 && cut {
        return Err(rt::error("ValueError", "wordwrap(): Argument #4 ($cut_long_words) cannot be true when argument #2 ($width) is 0"));
    }
    if t.is_empty() {
        return Ok(Value::from(""));
    }
    let width = width.max(0) as usize;
    let mut out = Vec::with_capacity(t.len() + t.len() / width.max(1) * brk.len());
    let (mut laststart, mut lastspace) = (0usize, 0usize);
    let mut cur = 0;
    while cur < t.len() {
        if t[cur] == brk[0] && cur + brk.len() < t.len() && t[cur..].starts_with(&brk) {
            out.extend_from_slice(&t[laststart..cur + brk.len()]);
            cur += brk.len() - 1;
            laststart = cur + 1;
            lastspace = laststart;
        } else if t[cur] == b' ' {
            if cur - laststart >= width {
                out.extend_from_slice(&t[laststart..cur]);
                out.extend_from_slice(&brk);
                laststart = cur + 1;
            }
            lastspace = cur;
        } else if cur - laststart >= width && cut && laststart >= lastspace {
            out.extend_from_slice(&t[laststart..cur]);
            out.extend_from_slice(&brk);
            laststart = cur;
            lastspace = cur;
        } else if cur - laststart >= width && laststart < lastspace {
            out.extend_from_slice(&t[laststart..lastspace]);
            out.extend_from_slice(&brk);
            lastspace += 1;
            laststart = lastspace;
        }
        cur += 1;
    }
    if laststart != cur {
        out.extend_from_slice(&t[laststart..cur.min(t.len())]);
    }
    Ok(Value::from_bytes(out))
}

pub fn strrev(a: &[Value]) -> Value {
    let mut t = b(a, 0);
    t.reverse();
    Value::from_bytes(t)
}

fn find(h: &[u8], n: &[u8], from: usize) -> Option<usize> {
    if n.is_empty() {
        return (from <= h.len()).then_some(from);
    }
    h.get(from..)?.windows(n.len()).position(|w| w == n).map(|p| p + from)
}

fn rfind(h: &[u8], n: &[u8]) -> Option<usize> {
    if n.len() > h.len() {
        return None;
    }
    (0..=h.len() - n.len()).rev().find(|&i| &h[i..i + n.len()] == n)
}

fn offset(len: usize, off: i64, f: &str) -> Result<usize, rt::Throw> {
    let o = if off < 0 { len as i64 + off } else { off };
    if o < 0 || o > len as i64 {
        return Err(rt::error("ValueError", &format!("{f}(): Argument #3 ($offset) must be contained in argument #1 ($haystack)")));
    }
    Ok(o as usize)
}

/// `stripos($haystack, $needle, $offset = 0)`.
pub fn stripos(a: &[Value]) -> R {
    let h = b(a, 0).to_ascii_lowercase();
    let from = offset(h.len(), arg(a, 2).int(), "stripos")?;
    Ok(find(&h, &b(a, 1).to_ascii_lowercase(), from).map_or(Value::Bool(false), |p| Value::Int(p as i64)))
}

/// `strripos($haystack, $needle)`.
pub fn strripos(a: &[Value]) -> Value {
    rfind(&b(a, 0).to_ascii_lowercase(), &b(a, 1).to_ascii_lowercase()).map_or(Value::Bool(false), |p| Value::Int(p as i64))
}

/// `substr_count($haystack, $needle, $offset = 0, $length = null)`: not overlapping.
pub fn substr_count(a: &[Value]) -> R {
    let h = b(a, 0);
    let n = b(a, 1);
    if n.is_empty() {
        return Err(rt::error("ValueError", "substr_count(): Argument #2 ($needle) cannot be empty"));
    }
    let st = offset(h.len(), arg(a, 2).int(), "substr_count")?;
    let end = match a.get(3).filter(|v| !v.is_null()) {
        None => h.len(),
        Some(l) => {
            let l = l.int();
            let e = if l < 0 { h.len() as i64 + l } else { st as i64 + l };
            if e < st as i64 || e > h.len() as i64 {
                return Err(rt::error("ValueError", "substr_count(): Argument #4 ($length) must be contained in argument #1 ($haystack)"));
            }
            e as usize
        }
    };
    let h = &h[st..end];
    let mut count = 0;
    let mut i = 0;
    while let Some(p) = find(h, &n, i) {
        count += 1;
        i = p + n.len();
    }
    Ok(Value::Int(count))
}

fn str_part(a: &[Value], fold: bool) -> Value {
    let h = b(a, 0);
    let (hh, nn) = if fold { (h.to_ascii_lowercase(), b(a, 1).to_ascii_lowercase()) } else { (h.clone(), b(a, 1)) };
    match find(&hh, &nn, 0) {
        Some(p) => Value::from_bytes(if arg(a, 2).truthy() { h[..p].to_vec() } else { h[p..].to_vec() }),
        None => Value::Bool(false),
    }
}

/// `strstr($haystack, $needle, $before_needle = false)`.
pub fn strstr(a: &[Value]) -> Value {
    str_part(a, false)
}

pub fn stristr(a: &[Value]) -> Value {
    str_part(a, true)
}

/// `strrchr($haystack, $needle)`: from the needle's first byte's last place.
pub fn strrchr(a: &[Value]) -> Value {
    let h = b(a, 0);
    let Some(&c) = b(a, 1).first() else { return Value::Bool(false) };
    h.iter().rposition(|&x| x == c).map_or(Value::Bool(false), |p| Value::from_bytes(h[p..].to_vec()))
}

/// `str_ireplace($search, $replace, $subject)`: ASCII letters in either case.
pub fn str_ireplace(a: &[Value]) -> Value {
    let subjects = arg(a, 2);
    let search: Vec<Vec<u8>> = match arg(a, 0) {
        Value::Array(x) => x.values().map(|v| v.bytes().into_owned()).collect(),
        v => vec![v.bytes().into_owned()],
    };
    let reps: Vec<Vec<u8>> = match arg(a, 1) {
        Value::Array(x) => x.values().map(|v| v.bytes().into_owned()).collect(),
        v => vec![v.bytes().into_owned(); search.len()],
    };
    let one = |t: &[u8]| -> Value {
        let mut cur = t.to_vec();
        for (i, sch) in search.iter().enumerate() {
            if sch.is_empty() {
                continue;
            }
            let rep = reps.get(i).cloned().unwrap_or_default();
            let low = cur.to_ascii_lowercase();
            let sl = sch.to_ascii_lowercase();
            let mut out = Vec::with_capacity(cur.len());
            let mut last = 0;
            let mut at = 0;
            while let Some(p) = find(&low, &sl, at) {
                out.extend_from_slice(&cur[last..p]);
                out.extend_from_slice(&rep);
                last = p + sl.len();
                at = last;
            }
            out.extend_from_slice(&cur[last..]);
            cur = out;
        }
        Value::from_bytes(cur)
    };
    match subjects {
        Value::Array(items) => {
            let mut out = Array::new();
            for (k, v) in items.iter() {
                out.set(k.clone(), one(&v.bytes()));
            }
            Value::from(out)
        }
        v => one(&v.bytes()),
    }
}

/// `strip_tags($string, $allowed_tags = null)`: tags, comments and `<?...?>` taken out; the
/// allowed ones (`"<b><i>"` or `['b', 'i']`) kept.
pub fn strip_tags(a: &[Value]) -> Value {
    let t = s(a, 0);
    let allowed: Vec<String> = match arg(a, 1) {
        Value::Array(x) => x.values().map(|v| v.string().to_ascii_lowercase()).collect(),
        Value::Null => Vec::new(),
        v => v.string().to_ascii_lowercase().split(['<', '>']).filter(|x| !x.is_empty()).map(str::to_string).collect(),
    };
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    let bytes = t.as_bytes();
    while i < t.len() {
        if bytes[i] == b'<' {
            if t[i..].starts_with("<!--") {
                i = t[i..].find("-->").map_or(t.len(), |e| i + e + 3);
                continue;
            }
            // a tag runs to its `>` (quotes inside are passed over)
            let mut j = i + 1;
            let mut q = None;
            while j < t.len() {
                let c = bytes[j];
                match q {
                    Some(qc) if c == qc => q = None,
                    Some(_) => {}
                    None if c == b'"' || c == b'\'' => q = Some(c),
                    None if c == b'>' => break,
                    None => {}
                }
                j += 1;
            }
            let tag = &t[i..(j + 1).min(t.len())];
            let name: String = tag.trim_start_matches('<').trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
            if !name.is_empty() && allowed.contains(&name) {
                out.push_str(tag);
            }
            i = j + 1;
            continue;
        }
        let next = t[i..].find('<').map_or(t.len(), |p| i + p);
        out.push_str(&t[i..next]);
        i = next;
    }
    Value::from(out)
}

/// `nl2br`-free `str_word_count($string)`: the count of words (letters, `'` and `-`).
pub fn str_word_count(a: &[Value]) -> Value {
    let t = b(a, 0);
    let mut n = 0;
    let mut inw = false;
    for c in t {
        let w = c.is_ascii_alphabetic() || c == b'\'' || c == b'-';
        if w && !inw {
            n += 1;
        }
        inw = w;
    }
    Value::Int(n)
}

// ---- version_compare ----------------------------------------------------------------------

fn canon(v: &str) -> String {
    let b = v.as_bytes();
    let mut out: Vec<u8> = vec![b[0]];
    let isdig = |c: u8| c.is_ascii_digit() && c != b'.';
    let isndig = |c: u8| !c.is_ascii_digit() && c != b'.';
    let mut lp = b[0];
    for &c in &b[1..] {
        let last = *out.last().unwrap_or(&0);
        if matches!(c, b'-' | b'_' | b'+') {
            if last != b'.' {
                out.push(b'.');
            }
        } else if (isndig(lp) && isdig(c)) || (isdig(lp) && isndig(c)) {
            if last != b'.' {
                out.push(b'.');
            }
            out.push(c);
        } else if !c.is_ascii_alphanumeric() {
            if last != b'.' {
                out.push(b'.');
            }
        } else {
            out.push(c);
        }
        lp = c;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn special(form: &str) -> i32 {
    const FORMS: [(&str, i32); 10] = [("dev", 0), ("alpha", 1), ("a", 1), ("beta", 2), ("b", 2), ("RC", 3), ("rc", 3), ("#", 4), ("pl", 5), ("p", 5)];
    FORMS.iter().find(|(n, _)| form.starts_with(n)).map_or(-6, |(_, v)| *v)
}

fn special_cmp(a: &str, b: &str) -> i32 {
    (special(a) - special(b)).signum()
}

/// PHP's version comparison: -1, 0 or 1.
pub fn version_cmp(v1: &str, v2: &str) -> i32 {
    if v1.is_empty() || v2.is_empty() {
        return match (v1.is_empty(), v2.is_empty()) {
            (true, true) => 0,
            (false, _) => 1,
            _ => -1,
        };
    }
    let c1 = if v1.starts_with('#') { v1.to_string() } else { canon(v1) };
    let c2 = if v2.starts_with('#') { v2.to_string() } else { canon(v2) };
    let p1: Vec<&str> = c1.split('.').collect();
    let p2: Vec<&str> = c2.split('.').collect();
    let mut i = 0;
    let mut compare = 0;
    while i < p1.len() && i < p2.len() && compare == 0 {
        let (a, b) = (p1[i], p2[i]);
        let da = a.starts_with(|c: char| c.is_ascii_digit());
        let db = b.starts_with(|c: char| c.is_ascii_digit());
        compare = match (da, db) {
            (true, true) => {
                let (x, y) = (a.parse::<i64>().unwrap_or(0), b.parse::<i64>().unwrap_or(0));
                (x > y) as i32 - (x < y) as i32
            }
            (false, false) => special_cmp(a, b),
            (true, false) => special_cmp("#N#", b),
            (false, true) => special_cmp(a, "#N#"),
        };
        i += 1;
    }
    if compare == 0 {
        if i < p1.len() {
            compare = if p1[i].starts_with(|c: char| c.is_ascii_digit()) { 1 } else { version_cmp(&p1[i..].join("."), "#N#") };
        } else if i < p2.len() {
            compare = if p2[i].starts_with(|c: char| c.is_ascii_digit()) { -1 } else { version_cmp("#N#", &p2[i..].join(".")) };
        }
    }
    compare
}

/// `version_compare($version1, $version2, $operator = null)`.
pub fn version_compare(a: &[Value]) -> R {
    let c = version_cmp(&s(a, 0), &s(a, 1));
    if !has(a, 2) {
        return Ok(Value::Int(c as i64));
    }
    Ok(Value::Bool(match s(a, 2).as_str() {
        "<" | "lt" => c < 0,
        "<=" | "le" => c <= 0,
        ">" | "gt" => c > 0,
        ">=" | "ge" => c >= 0,
        "==" | "eq" => c == 0,
        "!=" | "<>" | "ne" => c != 0,
        _ => return Err(rt::error("ValueError", "version_compare(): Argument #3 ($operator) must be a valid comparison operator")),
    }))
}

// ---- parse_url, parse_str -----------------------------------------------------------------

/// `parse_url($url, $component = -1)`: scheme, host, port, user, pass, path, query, fragment.
pub fn parse_url(a: &[Value]) -> Value {
    let url = s(a, 0);
    let Some(parts) = url_parts(&url) else { return Value::Bool(false) };
    let comp = if has(a, 1) { arg(a, 1).int() } else { -1 };
    let names = ["scheme", "host", "port", "user", "pass", "path", "query", "fragment"];
    if comp >= 0 {
        let Some(name) = names.get(comp as usize) else {
            return Value::Bool(false);
        };
        return parts.get(&(*name).into()).cloned().unwrap_or_default();
    }
    Value::from(parts)
}

fn url_parts(url: &str) -> Option<Array> {
    let mut out = Array::new();
    let mut rest = url;
    // the fragment, then the query
    let mut fragment = None;
    if let Some(i) = rest.find('#') {
        fragment = Some(&rest[i + 1..]);
        rest = &rest[..i];
    }
    let mut query = None;
    if let Some(i) = rest.find('?') {
        query = Some(&rest[i + 1..]);
        rest = &rest[..i];
    }
    // a scheme: letters, digits, + - . before ':' (not a port: "host:80")
    let mut scheme = None;
    if let Some(i) = rest.find(':') {
        let sch = &rest[..i];
        let after = &rest[i + 1..];
        let valid = !sch.is_empty() && sch.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && sch.starts_with(|c: char| c.is_ascii_alphabetic());
        let port_like = !after.is_empty() && after.chars().take_while(|c| *c != '/').all(|c| c.is_ascii_digit()) && !after.starts_with("//");
        if valid && !port_like {
            scheme = Some(sch);
            rest = after;
        } else if valid && port_like && !sch.contains(['/', '@']) {
            // "host:80/path": a host and its port, with no scheme
            let digits = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
            let n: i64 = after[..digits].parse().ok().filter(|n| (0..=65535).contains(n))?;
            out.set("host".into(), Value::from(sch));
            out.set("port".into(), Value::Int(n));
            rest = &after[digits..];
        }
    }
    if let Some(s) = scheme {
        out.set("scheme".into(), Value::from(s));
    }
    if let Some(auth_and_path) = rest.strip_prefix("//") {
        let end = auth_and_path.find('/').unwrap_or(auth_and_path.len());
        let auth = &auth_and_path[..end];
        rest = &auth_and_path[end..];
        let (userinfo, hostport) = match auth.rfind('@') {
            Some(i) => (Some(&auth[..i]), &auth[i + 1..]),
            None => (None, auth),
        };
        let (host, port) = if hostport.starts_with('[') {
            {
                let e = hostport.find(']')?;
                (&hostport[..=e], hostport[e + 1..].strip_prefix(':'))
            }
        } else {
            match hostport.rfind(':') {
                Some(i) => (&hostport[..i], Some(&hostport[i + 1..])),
                None => (hostport, None),
            }
        };
        if host.is_empty() && scheme.is_some_and(|s| s != "file") {
            return None;
        }
        if !host.is_empty() {
            out.set("host".into(), Value::from(host));
        }
        if let Some(p) = port.filter(|p| !p.is_empty()) {
            let n: i64 = p.parse().ok().filter(|n| (0..=65535).contains(n))?;
            out.set("port".into(), Value::Int(n));
        }
        if let Some(u) = userinfo {
            match u.split_once(':') {
                Some((user, pass)) => {
                    out.set("user".into(), Value::from(user));
                    out.set("pass".into(), Value::from(pass));
                }
                None => out.set("user".into(), Value::from(u)),
            }
        }
    }
    if !rest.is_empty() {
        out.set("path".into(), Value::from(rest));
    }
    if let Some(q) = query {
        out.set("query".into(), Value::from(q));
    }
    if let Some(f) = fragment {
        out.set("fragment".into(), Value::from(f));
    }
    // keep PHP's order: scheme, host, port, user, pass, path, query, fragment
    let mut ordered = Array::new();
    for n in ["scheme", "host", "port", "user", "pass", "path", "query", "fragment"] {
        if let Some(v) = out.get(&n.into()) {
            ordered.set(n.into(), v.clone());
        }
    }
    Some(ordered)
}

/// A query string read as PHP reads `$_GET`: `a=1&b[]=2&c[x]=3`.
pub fn parse_query(q: &[u8]) -> Array {
    let mut out = Value::from(Array::new());
    for pair in q.split(|&c| c == b'&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.iter().position(|&c| c == b'=') {
            Some(i) => (&pair[..i], &pair[i + 1..]),
            None => (pair, &b""[..]),
        };
        let key = String::from_utf8_lossy(&url_decode(k, true)).into_owned();
        let val = Value::from_bytes(url_decode(v, true));
        // "a[b][]": the name, then each bracket
        let (name, mut tail) = match key.find('[') {
            Some(i) if i > 0 => (key[..i].to_string(), &key[i..]),
            _ => (key.clone(), ""),
        };
        let name = name.replace([' ', '.'], "_");
        if name.is_empty() {
            continue;
        }
        let mut path = vec![rt::K::Key(Value::from(name))];
        while let Some(rest) = tail.strip_prefix('[') {
            let Some(e) = rest.find(']') else { break };
            let k = &rest[..e];
            path.push(if k.is_empty() { rt::K::Push } else { rt::K::Key(Value::from(k)) });
            tail = &rest[e + 1..];
        }
        let _ = rt::set_path(&mut out, &path, val);
    }
    match out {
        Value::Array(a) => (*a).clone(),
        _ => Array::new(),
    }
}

// ---- numbers ------------------------------------------------------------------------------

/// `intdiv($num1, $num2)`.
pub fn intdiv(a: &[Value]) -> R {
    let (x, y) = (arg(a, 0).int(), arg(a, 1).int());
    if y == 0 {
        return Err(rt::error("DivisionByZeroError", "Division by zero"));
    }
    if x == i64::MIN && y == -1 {
        return Err(rt::error("ArithmeticError", "Division of PHP_INT_MIN by -1 is not an integer"));
    }
    Ok(Value::Int(x / y))
}

pub fn fmod(a: &[Value]) -> Value {
    Value::Float(arg(a, 0).float() % arg(a, 1).float())
}

pub fn sqrt(a: &[Value]) -> Value {
    Value::Float(arg(a, 0).float().sqrt())
}

pub fn pow(a: &[Value]) -> Value {
    arg(a, 0).pow(&arg(a, 1))
}

pub fn pi(_: &[Value]) -> Value {
    Value::Float(std::f64::consts::PI)
}

/// `log($num, $base = M_E)`.
pub fn log(a: &[Value]) -> Value {
    let x = arg(a, 0).float();
    Value::Float(if has(a, 1) { x.ln() / arg(a, 1).float().ln() } else { x.ln() })
}

pub fn log10(a: &[Value]) -> Value {
    Value::Float(arg(a, 0).float().log10())
}

pub fn exp(a: &[Value]) -> Value {
    Value::Float(arg(a, 0).float().exp())
}

pub fn is_nan(a: &[Value]) -> Value {
    Value::Bool(arg(a, 0).float().is_nan())
}

pub fn is_finite(a: &[Value]) -> Value {
    Value::Bool(arg(a, 0).float().is_finite())
}

pub fn is_infinite(a: &[Value]) -> Value {
    Value::Bool(arg(a, 0).float().is_infinite())
}

/// The digits of `s` in `base`, others passed over: an integer, or a float when it is too big.
fn from_base(t: &[u8], base: u32) -> Value {
    let mut n: i64 = 0;
    let mut f: Option<f64> = None;
    for &c in t {
        let Some(d) = char::from(c).to_digit(base) else { continue };
        match f {
            Some(x) => f = Some(x * base as f64 + d as f64),
            None => match n.checked_mul(base as i64).and_then(|m| m.checked_add(d as i64)) {
                Some(m) => n = m,
                None => f = Some(n as f64 * base as f64 + d as f64),
            },
        }
    }
    f.map_or(Value::Int(n), Value::Float)
}

pub fn hexdec(a: &[Value]) -> Value {
    from_base(&b(a, 0), 16)
}
pub fn octdec(a: &[Value]) -> Value {
    from_base(&b(a, 0), 8)
}
pub fn bindec(a: &[Value]) -> Value {
    from_base(&b(a, 0), 2)
}

pub fn dechex(a: &[Value]) -> Value {
    Value::from(format!("{:x}", arg(a, 0).int() as u64))
}
pub fn decoct(a: &[Value]) -> Value {
    Value::from(format!("{:o}", arg(a, 0).int() as u64))
}
pub fn decbin(a: &[Value]) -> Value {
    Value::from(format!("{:b}", arg(a, 0).int() as u64))
}

/// `base_convert($num, $from, $to)`.
pub fn base_convert(a: &[Value]) -> R {
    let (from, to) = (arg(a, 1).int(), arg(a, 2).int());
    if !(2..=36).contains(&from) {
        return Err(rt::error("ValueError", "base_convert(): Argument #2 ($from_base) must be between 2 and 36 (inclusive)"));
    }
    if !(2..=36).contains(&to) {
        return Err(rt::error("ValueError", "base_convert(): Argument #3 ($to_base) must be between 2 and 36 (inclusive)"));
    }
    let mut n = match from_base(&b(a, 0).to_ascii_lowercase(), from as u32) {
        Value::Int(n) => n as u64,
        v => v.float() as u64,
    };
    if n == 0 {
        return Ok(Value::from("0"));
    }
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    while n > 0 {
        out.push(digits[(n % to as u64) as usize]);
        n /= to as u64;
    }
    out.reverse();
    Ok(Value::from_bytes(out))
}

// ---- arrays -------------------------------------------------------------------------------

fn list(a: &[Value], i: usize) -> Array {
    a.get(i).and_then(Value::as_array).cloned().unwrap_or_default()
}

/// `array_fill_keys($keys, $value)`.
pub fn array_fill_keys(a: &[Value]) -> Value {
    let mut out = Array::new();
    for k in list(a, 0).values() {
        out.set(Key::of(k), arg(a, 1));
    }
    Value::from(out)
}

/// `array_pad($array, $length, $value)`: integer keys numbered again, string keys kept.
pub fn array_pad(a: &[Value]) -> Value {
    let arr = list(a, 0);
    let size = arg(a, 1).int();
    let want = size.unsigned_abs() as usize;
    if want <= arr.len() {
        return Value::from(arr);
    }
    let pads = (want - arr.len()).min(1 << 24);
    let mut out = Array::new();
    let add = |out: &mut Array, k: &Key, v: &Value| match k {
        Key::Int(_) => out.push(v.clone()),
        Key::Str(_) => out.set(k.clone(), v.clone()),
    };
    if size < 0 {
        for _ in 0..pads {
            out.push(arg(a, 2));
        }
    }
    for (k, v) in arr.iter() {
        add(&mut out, k, v);
    }
    if size > 0 {
        for _ in 0..pads {
            out.push(arg(a, 2));
        }
    }
    Value::from(out)
}

/// `array_intersect($array, ...$arrays)`: the first's items whose value (as a string) is in every other.
pub fn array_intersect(a: &[Value]) -> Value {
    let sets: Vec<std::collections::HashSet<Vec<u8>>> = a[1.min(a.len())..].iter().map(|x| x.as_array().map(|x| x.values().map(|v| v.bytes().into_owned()).collect()).unwrap_or_default()).collect();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        let sv = v.bytes();
        if sets.iter().all(|s| s.contains(sv.as_ref())) {
            out.set(k.clone(), v.clone());
        }
    }
    Value::from(out)
}

/// `array_diff_assoc($array, ...$arrays)`: the first's items not in any other with the same key
/// and value (as a string).
pub fn array_diff_assoc(a: &[Value]) -> Value {
    let others: Vec<Array> = (1..a.len()).map(|i| list(a, i)).collect();
    let mut out = Array::new();
    for (k, v) in list(a, 0).iter() {
        let sv = v.bytes();
        if !others.iter().any(|o| o.get(k).is_some_and(|x| x.bytes() == sv)) {
            out.set(k.clone(), v.clone());
        }
    }
    Value::from(out)
}

/// `array_count_values($array)`: how many times each value (an int or a string) is there.
pub fn array_count_values(a: &[Value]) -> Value {
    let mut out = Array::new();
    for v in list(a, 0).values() {
        if !matches!(v, Value::Int(_) | Value::Str(_) | Value::Bytes(_)) {
            eprintln!("PHP Warning: array_count_values(): Can only count string and integer values, entry skipped");
            continue;
        }
        let k = Key::of(v);
        let n = out.get(&k).map_or(0, Value::int);
        out.set(k, Value::Int(n + 1));
    }
    Value::from(out)
}

/// `array_product($array)`.
pub fn array_product(a: &[Value]) -> Value {
    list(a, 0).values().fold(Value::Int(1), |acc, v| acc.mul(v))
}

pub fn array_is_list(a: &[Value]) -> Value {
    Value::Bool(list(a, 0).is_list())
}

/// `array_reduce($array, $callback, $initial = null)`.
pub fn array_reduce(a: &[Value]) -> R {
    let cb = arg(a, 1);
    let mut acc = arg(a, 2);
    for v in list(a, 0).values() {
        acc = rt::invoke(&cb, &mut [acc, v.clone()])?;
    }
    Ok(acc)
}

// ---- var_export ---------------------------------------------------------------------------

/// A float as var_export and json_encode write it (PHP's serialize_precision -1: the shortest
/// digits that read back the same; `.0` on a whole number; E notation past 15 digits).
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "NAN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let e = format!("{x:e}"); // "1.2345e-5": the shortest digits
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let sign = if neg { "-" } else { "" };
    if !(-5..15).contains(&exp) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        return format!("{sign}{first}.{rest}E{}{}", if exp < 0 { "-" } else { "+" }, exp.abs());
    }
    if exp < 0 {
        return format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize));
    }
    let point = exp as usize + 1;
    if digits.len() <= point {
        format!("{sign}{digits}{}.0", "0".repeat(point - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..point], &digits[point..])
    }
}

fn export_str(t: &[u8], out: &mut Vec<u8>) {
    out.push(b'\'');
    let mut i = 0;
    while i < t.len() {
        match t[i] {
            b'\'' => out.extend_from_slice(b"\\'"),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0 => out.extend_from_slice(b"' . \"\\0\" . '"),
            c => out.push(c),
        }
        i += 1;
    }
    out.push(b'\'');
}

fn export(v: &Value, depth: usize, out: &mut Vec<u8>) {
    let pad = |n: usize| " ".repeat(n);
    match v {
        Value::Null => out.extend_from_slice(b"NULL"),
        Value::Bool(x) => out.extend_from_slice(if *x { b"true" } else { b"false" }),
        Value::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
        Value::Float(x) => out.extend_from_slice(float_repr(*x).as_bytes()),
        Value::Str(_) | Value::Bytes(_) => export_str(&v.bytes(), out),
        Value::Array(a) => {
            out.extend_from_slice(b"array (\n");
            if depth < 256 {
                for (k, x) in a.iter() {
                    out.extend_from_slice(pad(depth * 2 + 2).as_bytes());
                    match k {
                        Key::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
                        Key::Str(s) => export_str(s.as_bytes(), out),
                    }
                    out.extend_from_slice(b" => ");
                    if matches!(x, Value::Array(_) | Value::Obj(_)) {
                        out.push(b'\n');
                        out.extend_from_slice(pad(depth * 2 + 2).as_bytes());
                    }
                    export(x, depth + 1, out);
                    out.extend_from_slice(b",\n");
                }
            }
            out.extend_from_slice(pad(depth * 2).as_bytes());
            out.push(b')');
        }
        Value::Obj(o) => {
            let props = o.to_array();
            if o.class.name == "stdClass" {
                out.extend_from_slice(b"(object) array(\n");
            } else {
                out.extend_from_slice(format!("\\{}::__set_state(array(\n", o.class.name).as_bytes());
            }
            for (k, x) in props.iter() {
                out.extend_from_slice(pad(depth * 2 + 3).as_bytes());
                export_str(k.to_string().as_bytes(), out);
                out.extend_from_slice(b" => ");
                if matches!(x, Value::Array(_) | Value::Obj(_)) {
                    out.push(b'\n');
                    out.extend_from_slice(pad(depth * 2 + 2).as_bytes());
                }
                export(x, depth + 1, out);
                out.extend_from_slice(b",\n");
            }
            out.extend_from_slice(pad(depth * 2).as_bytes());
            out.extend_from_slice(if o.class.name == "stdClass" { b")" } else { b"))" });
        }
        Value::Func(_) => out.extend_from_slice(b"\\Closure::__set_state(array(\n))"),
    }
}

/// `var_export($value, $return = false)`.
pub fn var_export(a: &[Value]) -> Value {
    let mut out = Vec::new();
    export(&arg(a, 0), 0, &mut out);
    let v = Value::from_bytes(out);
    if arg(a, 1).truthy() {
        v
    } else {
        rt::echo(&v);
        Value::Null
    }
}

// ---- var_dump -----------------------------------------------------------------------------

/// A float as var_dump writes it: serialize_precision -1 without the `.0` (`float(2)`, `float(-0)`).
fn dump_float(x: f64) -> String {
    let r = float_repr(x);
    match r.strip_suffix(".0") {
        Some(t) if !r.contains('E') => t.to_string(),
        _ => r,
    }
}

fn dump(v: &Value, depth: usize, seen: &mut Vec<u64>, out: &mut Vec<u8>) {
    let pad = " ".repeat(depth * 2);
    out.extend_from_slice(pad.as_bytes());
    match v {
        Value::Null => out.extend_from_slice(b"NULL\n"),
        Value::Bool(x) => out.extend_from_slice(format!("bool({x})\n").as_bytes()),
        Value::Int(n) => out.extend_from_slice(format!("int({n})\n").as_bytes()),
        Value::Float(x) => out.extend_from_slice(format!("float({})\n", dump_float(*x)).as_bytes()),
        Value::Str(_) | Value::Bytes(_) => {
            let b = v.bytes();
            out.extend_from_slice(format!("string({}) \"", b.len()).as_bytes());
            out.extend_from_slice(&b);
            out.extend_from_slice(b"\"\n");
        }
        Value::Array(a) => {
            out.extend_from_slice(format!("array({}) {{\n", a.len()).as_bytes());
            if depth < 256 {
                for (k, x) in a.iter() {
                    out.extend_from_slice(pad.as_bytes());
                    match k {
                        Key::Int(n) => out.extend_from_slice(format!("  [{n}]=>\n").as_bytes()),
                        Key::Str(s) => out.extend_from_slice(format!("  [\"{s}\"]=>\n").as_bytes()),
                    }
                    dump(x, depth + 1, seen, out);
                }
            }
            out.extend_from_slice(pad.as_bytes());
            out.extend_from_slice(b"}\n");
        }
        Value::Obj(o) => {
            if seen.contains(&o.id) {
                out.extend_from_slice(b"*RECURSION*\n");
                return;
            }
            // phs's own (`\0...`) are not the program's
            let props: Vec<(Key, Value)> = o.to_array().iter().filter(|(k, _)| !k.to_string().starts_with('\0')).map(|(k, x)| (k.clone(), x.clone())).collect();
            let mut hidden: Vec<&str> = Vec::new();
            let mut at = Some(o.class);
            let mut n = 0;
            while let Some(c) = at {
                hidden.extend_from_slice(c.hidden);
                n += 1;
                at = if n > 64 { None } else { c.parent.and_then(rt::class) };
            }
            out.extend_from_slice(format!("object({})#{} ({}) {{\n", o.class.name, o.id, props.len()).as_bytes());
            seen.push(o.id);
            if depth < 256 {
                for (k, x) in &props {
                    out.extend_from_slice(pad.as_bytes());
                    let name = k.to_string();
                    // phs keeps "not public" without private or protected: shown as protected
                    let vis = if hidden.contains(&name.as_str()) { ":protected" } else { "" };
                    out.extend_from_slice(format!("  [\"{name}\"{vis}]=>\n").as_bytes());
                    dump(x, depth + 1, seen, out);
                }
            }
            seen.pop();
            out.extend_from_slice(pad.as_bytes());
            out.extend_from_slice(b"}\n");
        }
        Value::Func(_) => out.extend_from_slice(b"object(Closure)#0 (0) {\n}\n"),
    }
}

/// `var_dump(...$values)`.
pub fn var_dump(a: &[Value]) -> Value {
    let mut out = Vec::new();
    for v in a {
        dump(v, 0, &mut Vec::new(), &mut out);
    }
    rt::echo(&Value::from_bytes(out));
    Value::Null
}

// ---- print_r ------------------------------------------------------------------------------

/// What print_r writes for a value at `indent` (Zend's `zend_print_zval_r`): an array or an
/// object over lines, each item 4 further in, a nested one 8; anything else as echo writes it.
fn print_r_to(v: &Value, indent: usize, seen: &mut Vec<u64>, out: &mut Vec<u8>) {
    let items = |list: &[(String, Value)], indent: usize, seen: &mut Vec<u64>, out: &mut Vec<u8>| {
        out.extend_from_slice(" ".repeat(indent).as_bytes());
        out.extend_from_slice(b"(\n");
        // as deep as var_dump goes: a deeper one is cut, never the stack run out
        if indent < 256 * 8 {
            for (k, x) in list {
                out.extend_from_slice(" ".repeat(indent + 4).as_bytes());
                out.push(b'[');
                out.extend_from_slice(k.as_bytes());
                out.extend_from_slice(b"] => ");
                print_r_to(x, indent + 8, seen, out);
                out.push(b'\n');
            }
        }
        out.extend_from_slice(" ".repeat(indent).as_bytes());
        out.extend_from_slice(b")\n");
    };
    match v {
        Value::Array(a) => {
            out.extend_from_slice(b"Array\n");
            let list: Vec<(String, Value)> = a.iter().map(|(k, x)| (k.to_string(), x.clone())).collect();
            items(&list, indent, seen, out);
        }
        Value::Obj(o) => {
            out.extend_from_slice(format!("{} Object\n", o.class.name).as_bytes());
            if seen.contains(&o.id) {
                out.extend_from_slice(b" *RECURSION*");
                return;
            }
            let mut hidden: Vec<&str> = Vec::new();
            let mut at = Some(o.class);
            let mut n = 0;
            while let Some(c) = at {
                hidden.extend_from_slice(c.hidden);
                n += 1;
                at = if n > 64 { None } else { c.parent.and_then(rt::class) };
            }
            // phs's own (`\0...`) are not the program's; "not public" is shown as protected, as var_dump does
            let list: Vec<(String, Value)> = o
                .to_array()
                .iter()
                .filter(|(k, _)| !k.to_string().starts_with('\0'))
                .map(|(k, x)| {
                    let name = k.to_string();
                    let shown = if hidden.contains(&name.as_str()) { format!("{name}:protected") } else { name };
                    (shown, x.clone())
                })
                .collect();
            seen.push(o.id);
            items(&list, indent, seen, out);
            seen.pop();
        }
        Value::Func(_) => {
            out.extend_from_slice(b"Closure Object\n");
            items(&[], indent, seen, out);
        }
        _ => out.extend_from_slice(&v.bytes()),
    }
}

/// `print_r($value, $return = false)`: written out (true), or given back as a string.
pub fn print_r(a: &[Value]) -> Value {
    let mut out = Vec::new();
    print_r_to(&arg(a, 0), 0, &mut Vec::new(), &mut out);
    let v = Value::from_bytes(out);
    if arg(a, 1).truthy() {
        v
    } else {
        rt::echo(&v);
        Value::Bool(true)
    }
}

// ---- filter_var ---------------------------------------------------------------------------

/// An e-mail address as PHP's FILTER_VALIDATE_EMAIL takes one (RFC 5321's dot-atom: the local
/// part's characters, no dot first, last or twice; a domain of labels, letters, digits and `-`
/// not at either end; or an address in brackets).
pub fn is_email(e: &str) -> bool {
    if e.len() > 320 {
        return false;
    }
    let Some((local, domain)) = e.rsplit_once('@') else { return false };
    if local.is_empty() || local.len() > 64 || domain.is_empty() {
        return false;
    }
    let local_ok = if local.starts_with('"') && local.ends_with('"') && local.len() >= 2 {
        local[1..local.len() - 1].bytes().all(|c| (32..127).contains(&c) && c != b'"' && c != b'\\')
    } else {
        !local.starts_with('.') && !local.ends_with('.') && !local.contains("..") && local.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+/=?^_`{|}~.-".contains(&c))
    };
    if !local_ok {
        return false;
    }
    if let Some(ip) = domain.strip_prefix('[').and_then(|d| d.strip_suffix(']')) {
        return ip.parse::<std::net::Ipv4Addr>().is_ok() || ip.strip_prefix("IPv6:").is_some_and(|x| x.parse::<std::net::Ipv6Addr>().is_ok());
    }
    let labels: Vec<&str> = domain.split('.').collect();
    labels.len() >= 2 && labels.iter().all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
}

/// `filter_var($value, $filter = FILTER_DEFAULT, $options = 0)`: VALIDATE_EMAIL, _BOOL, _INT,
/// _FLOAT, _URL, _IP, DEFAULT; FILTER_NULL_ON_FAILURE; min_range / max_range / default.
pub fn filter_var(a: &[Value]) -> Value {
    let v = arg(a, 0);
    let filter = if has(a, 1) { arg(a, 1).int() } else { 516 };
    let opt = arg(a, 2);
    let (flags, options) = match &opt {
        Value::Array(o) => (o.get(&"flags".into()).map_or(0, Value::int), o.get(&"options".into()).and_then(Value::as_array).cloned().unwrap_or_default()),
        v => (v.int(), Array::new()),
    };
    let null_on_fail = flags & 134_217_728 != 0;
    let fail = || {
        if let Some(d) = options.get(&"default".into()) {
            d.clone()
        } else if null_on_fail {
            NULL
        } else {
            Value::Bool(false)
        }
    };
    if matches!(v, Value::Array(_) | Value::Obj(_) | Value::Func(_)) {
        return fail();
    }
    let t = v.string();
    let tt = t.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\0']);
    match filter {
        274 => {
            if is_email(&t) {
                Value::from(t)
            } else {
                fail()
            }
        }
        258 => {
            if let Value::Bool(x) = v {
                return Value::Bool(x);
            }
            match tt.to_ascii_lowercase().as_str() {
                "1" | "true" | "on" | "yes" => Value::Bool(true),
                "0" | "false" | "off" | "no" => Value::Bool(false),
                "" if !null_on_fail => Value::Bool(false),
                "" => Value::Bool(false),
                _ => {
                    if null_on_fail {
                        NULL
                    } else {
                        Value::Bool(false)
                    }
                }
            }
        }
        257 => {
            let n = match v {
                Value::Int(n) => Some(n),
                Value::Bool(true) => Some(1),
                _ => {
                    let d = tt.strip_prefix(['+', '-']).unwrap_or(tt);
                    let ok = !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()) && (d == "0" || !d.starts_with('0'));
                    if ok {
                        tt.parse::<i64>().ok()
                    } else {
                        None
                    }
                }
            };
            match n {
                Some(n) if options.get(&"min_range".into()).is_none_or(|m| n >= m.int()) && options.get(&"max_range".into()).is_none_or(|m| n <= m.int()) => Value::Int(n),
                _ => fail(),
            }
        }
        259 => match v {
            Value::Int(n) => Value::Float(n as f64),
            Value::Float(x) => Value::Float(x),
            _ => match tt.parse::<f64>() {
                Ok(x) if !tt.is_empty() && tt.bytes().all(|c| c.is_ascii_digit() || b"+-.eE".contains(&c)) => Value::Float(x),
                _ => fail(),
            },
        },
        273 => match url_parts(&t) {
            Some(p) if p.get(&"scheme".into()).is_some() && (p.get(&"host".into()).is_some() || matches!(p.get(&"scheme".into()).map(Value::string).as_deref(), Some("mailto" | "news" | "file"))) && t.is_ascii() => Value::from(t),
            _ => fail(),
        },
        275 => {
            let v4 = flags & 1_048_576 != 0;
            let v6 = flags & 2_097_152 != 0;
            let ok4 = tt.parse::<std::net::Ipv4Addr>().is_ok() && !v6;
            let ok6 = tt.parse::<std::net::Ipv6Addr>().is_ok() && !v4;
            if ok4 || ok6 {
                Value::from(t)
            } else {
                fail()
            }
        }
        _ => Value::from(t),
    }
}

// ---- PHP itself ---------------------------------------------------------------------------

fn since_epoch() -> std::time::Duration {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
}

/// `microtime($as_float = false)`: "0.12345600 1765000000", or the seconds as a float.
pub fn microtime(a: &[Value]) -> Value {
    let d = since_epoch();
    if arg(a, 0).truthy() {
        Value::Float(d.as_secs_f64())
    } else {
        Value::from(format!("0.{:06}00 {}", d.subsec_micros(), d.as_secs()))
    }
}

/// `hrtime($as_number = false)`: nanoseconds from a fixed moment.
pub fn hrtime(a: &[Value]) -> Value {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let ns = START.get_or_init(std::time::Instant::now).elapsed().as_nanos() as i64 + 1;
    if arg(a, 0).truthy() {
        Value::Int(ns)
    } else {
        Value::from(Array::from_values([Value::Int(ns / 1_000_000_000), Value::Int(ns % 1_000_000_000)]))
    }
}

/// `gmdate($format, $timestamp = time())`.
pub fn gmdate(a: &[Value]) -> Value {
    let ts = if has(a, 1) { arg(a, 1).int() } else { since_epoch().as_secs() as i64 };
    Value::from(super::f::date_text(&s(a, 0), ts, 0))
}

pub fn usleep(a: &[Value]) -> Value {
    std::thread::sleep(std::time::Duration::from_micros(arg(a, 0).int().clamp(0, 60_000_000) as u64));
    Value::Null
}

pub fn sleep(a: &[Value]) -> Value {
    std::thread::sleep(std::time::Duration::from_secs(arg(a, 0).int().clamp(0, 60) as u64));
    Value::Int(0)
}

pub fn gethostname(_: &[Value]) -> Value {
    let name = std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")).ok().or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()));
    name.map_or(Value::Bool(false), Value::from)
}

/// `error_log($message)`: to the server's log (standard error).
pub fn error_log(a: &[Value]) -> Value {
    eprintln!("{}", s(a, 0));
    Value::Bool(true)
}

/// `trigger_error($message, $level = E_USER_NOTICE)`.
pub fn trigger_error(a: &[Value]) -> Value {
    eprintln!("PHP Notice: {}", s(a, 0));
    Value::Bool(true)
}

thread_local! {
    static INI: RefCell<std::collections::HashMap<String, String>> = RefCell::new(std::collections::HashMap::new());
    static REPORTING: std::cell::Cell<i64> = const { std::cell::Cell::new(32767) };
}

/// The settings PHP starts with that sites read back.
fn ini_default(k: &str) -> Option<&'static str> {
    Some(match k {
        "display_errors" => "0",
        "memory_limit" => "128M",
        "max_execution_time" => "30",
        "date.timezone" => "Asia/Bangkok",
        "default_charset" => "UTF-8",
        "upload_max_filesize" => "2M",
        "post_max_size" => "8M",
        "session.gc_maxlifetime" => "1440",
        "pcre.backtrack_limit" => "1000000",
        _ => return None,
    })
}

/// `ini_set($option, $value)`: the old value (kept for this request; nothing in phs changes).
pub fn ini_set(a: &[Value]) -> Value {
    let k = s(a, 0);
    let old = INI.with(|i| i.borrow().get(&k).cloned()).or_else(|| ini_default(&k).map(str::to_string));
    INI.with(|i| i.borrow_mut().insert(k, s(a, 1)));
    old.map_or(Value::Bool(false), Value::from)
}

/// `ini_restore($option)`: the setting back to its first value (null, as PHP 8's void).
pub fn ini_restore(a: &[Value]) -> Value {
    let k = s(a, 0);
    INI.with(|i| i.borrow_mut().remove(&k));
    Value::default()
}

/// A new request: what the last one set with `ini_set` is gone, as PHP starts each anew.
pub fn ini_reset() {
    INI.with(|i| i.borrow_mut().clear());
}

/// A setting now (what `ini_set` gave this request, else its first value).
pub fn ini(k: &str) -> Option<String> {
    INI.with(|i| i.borrow().get(k).cloned()).or_else(|| ini_default(k).map(str::to_string))
}

pub fn ini_get(a: &[Value]) -> Value {
    let k = s(a, 0);
    INI.with(|i| i.borrow().get(&k).cloned()).or_else(|| ini_default(&k).map(str::to_string)).map_or(Value::Bool(false), Value::from)
}

/// `error_reporting($level = null)`: the old level.
pub fn error_reporting(a: &[Value]) -> Value {
    let old = REPORTING.with(|r| r.get());
    if has(a, 0) {
        REPORTING.with(|r| r.set(arg(a, 0).int()));
    }
    Value::Int(old)
}

/// `set_time_limit($secs)`: the page's clock starts again, `secs` from now (0: none), as PHP;
/// phs's watch then answers 503 past it in place of `--page-limit`. True as PHP (also off a server).
pub fn set_time_limit(a: &[Value]) -> Value {
    let secs = a.first().map(|v| v.int()).unwrap_or(0).max(0) as u64;
    crate::server::set_time_limit(secs);
    Value::Bool(true)
}

/// `extension_loaded($name)`: what phs does itself; PDO and pdo_mysql when the site has phs-db
/// (its `PDO` class given to rt).
pub fn extension_loaded(a: &[Value]) -> Value {
    let n = s(a, 0).to_ascii_lowercase();
    Value::Bool(match n.as_str() {
        "core" | "standard" | "date" | "pcre" | "json" | "mbstring" | "ctype" | "hash" | "spl" | "filter" | "random" | "zip" | "zlib" | "session" | "reflection" | "curl" | "openssl" => true,
        "pdo" | "pdo_mysql" => super::rt::class("PDO").is_some(),
        _ => false,
    })
}

/// `set_error_handler`, `set_exception_handler`: the old handler (none). phs writes PHP's
/// warnings to its log; an exception no code catches answers 500.
pub fn set_handler(_: &[Value]) -> Value {
    Value::Null
}

pub fn restore_handler(_: &[Value]) -> Value {
    Value::Bool(true)
}

/// Zones without summer time, by name: seconds east of UTC.
fn zone_offset(name: &str) -> Option<i64> {
    Some(match name {
        "UTC" | "GMT" | "Etc/UTC" | "Universal" | "Zulu" => 0,
        "Asia/Bangkok" | "Asia/Ho_Chi_Minh" | "Asia/Saigon" | "Asia/Jakarta" | "Asia/Vientiane" | "Asia/Phnom_Penh" | "Asia/Pontianak" | "Asia/Novosibirsk" | "Asia/Krasnoyarsk" | "Etc/GMT-7" => 7 * 3600,
        "Asia/Yangon" | "Asia/Rangoon" => 6 * 3600 + 1800,
        "Asia/Dhaka" | "Asia/Thimphu" | "Asia/Almaty" | "Etc/GMT-6" => 6 * 3600,
        "Asia/Kolkata" | "Asia/Calcutta" | "Asia/Colombo" => 5 * 3600 + 1800,
        "Asia/Kathmandu" => 5 * 3600 + 2700,
        "Asia/Karachi" | "Asia/Tashkent" | "Etc/GMT-5" => 5 * 3600,
        "Asia/Dubai" | "Asia/Muscat" | "Etc/GMT-4" => 4 * 3600,
        "Asia/Riyadh" | "Asia/Qatar" | "Asia/Kuwait" | "Asia/Baghdad" | "Europe/Moscow" | "Africa/Nairobi" | "Etc/GMT-3" => 3 * 3600,
        "Asia/Singapore" | "Asia/Kuala_Lumpur" | "Asia/Manila" | "Asia/Hong_Kong" | "Asia/Shanghai" | "Asia/Taipei" | "Asia/Makassar" | "Asia/Brunei" | "Asia/Macau" | "Australia/Perth" | "Etc/GMT-8" => 8 * 3600,
        "Asia/Tokyo" | "Asia/Seoul" | "Asia/Jayapura" | "Asia/Pyongyang" | "Etc/GMT-9" => 9 * 3600,
        "Australia/Brisbane" | "Pacific/Guam" | "Etc/GMT-10" => 10 * 3600,
        _ => return None,
    })
}

static ZONE_NAME: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// `date_default_timezone_set($zone)`: a zone without summer time (Asia's, UTC); another is
/// refused, with PHP's notice, and the zone stays as it was.
pub fn date_default_timezone_set(a: &[Value]) -> Value {
    let name = s(a, 0);
    match zone_offset(&name) {
        Some(off) => {
            super::f::set_zone(off);
            if let Ok(mut z) = ZONE_NAME.lock() {
                *z = name;
            }
            Value::Bool(true)
        }
        None => {
            eprintln!("PHP Notice: date_default_timezone_set(): Timezone ID '{name}' is invalid (phs knows the zones without summer time)");
            Value::Bool(false)
        }
    }
}

pub fn date_default_timezone_get(_: &[Value]) -> Value {
    let n = ZONE_NAME.lock().map(|z| z.clone()).unwrap_or_default();
    Value::from(if n.is_empty() { "Asia/Bangkok".to_string() } else { n })
}

/// A zone's offset by its name, for DateTimeZone.
pub fn zone_by_name(name: &str) -> Option<i64> {
    zone_offset(name).or_else(|| {
        // "+07:00", "-0530"
        let (sg, rest) = match name.as_bytes().first()? {
            b'+' => (1, &name[1..]),
            b'-' => (-1, &name[1..]),
            _ => return None,
        };
        let d: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
        let (h, m) = match d.len() {
            1 | 2 => (d.parse::<i64>().ok()?, 0),
            4 => (d[..2].parse::<i64>().ok()?, d[2..].parse::<i64>().ok()?),
            _ => return None,
        };
        Some(sg * (h * 3600 + m * 60))
    })
}

// ---- pack, unpack -------------------------------------------------------------------------

/// One code of a format: the letter, its count (None: `*`), and (unpack) its name.
fn codes(format: &str, named: bool) -> Vec<(u8, Option<usize>, bool, String)> {
    let mut out = Vec::new();
    let parts: Vec<&str> = if named { format.split('/').collect() } else { vec![format] };
    for part in parts {
        let b = part.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let c = b[i];
            i += 1;
            let (count, given) = if b.get(i) == Some(&b'*') {
                i += 1;
                (None, true)
            } else {
                let st = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                if i > st {
                    (part[st..i].parse().ok(), true)
                } else {
                    (Some(1), false)
                }
            };
            if named {
                // unpack: the rest of this part is the name
                out.push((c, count, given, part[i..].to_string()));
                break;
            }
            out.push((c, count, given, String::new()));
        }
    }
    out
}

fn width(c: u8) -> Option<usize> {
    Some(match c {
        b'c' | b'C' => 1,
        b's' | b'S' | b'n' | b'v' => 2,
        b'i' | b'I' | b'l' | b'L' | b'N' | b'V' | b'f' | b'g' | b'G' => 4,
        b'q' | b'Q' | b'J' | b'P' | b'd' | b'e' | b'E' => 8,
        _ => return None,
    })
}

/// `pack($format, ...$values)`.
pub fn pack(a: &[Value]) -> R {
    let fmt = s(a, 0);
    let mut args = a.iter().skip(1);
    let mut out: Vec<u8> = Vec::new();
    for (c, count, _, _) in codes(&fmt, false) {
        match c {
            b'a' | b'A' | b'Z' => {
                let v = args.next().ok_or_else(|| rt::error("ValueError", &format!("Type {}: not enough arguments", c as char)))?;
                let t = v.bytes();
                let n = match count {
                    None => t.len() + (c == b'Z') as usize,
                    Some(n) => n,
                };
                let take = if c == b'Z' { t.len().min(n.saturating_sub(1)) } else { t.len().min(n) };
                out.extend_from_slice(&t[..take]);
                let fill = if c == b'A' { b' ' } else { 0 };
                out.extend(std::iter::repeat_n(fill, n - take));
            }
            b'h' | b'H' => {
                let v = args.next().ok_or_else(|| rt::error("ValueError", &format!("Type {}: not enough arguments", c as char)))?;
                let t = v.bytes();
                let n = count.unwrap_or(t.len()).min(t.len());
                let nib = |x: u8| char::from(x).to_digit(16).unwrap_or(0) as u8;
                for pair in t[..n].chunks(2) {
                    let (x, y) = (nib(pair[0]), pair.get(1).map_or(0, |&y| nib(y)));
                    out.push(if c == b'H' { x << 4 | y } else { y << 4 | x });
                }
            }
            b'x' => out.extend(std::iter::repeat_n(0, count.unwrap_or(0))),
            b'X' => {
                let n = count.unwrap_or(0).min(out.len());
                out.truncate(out.len() - n);
            }
            b'@' => out.resize(count.unwrap_or(0), 0),
            c if width(c).is_some() => {
                let n = match count {
                    Some(n) => n,
                    None => args.len(),
                };
                for _ in 0..n {
                    let v = args.next().ok_or_else(|| rt::error("ValueError", &format!("Type {}: too few arguments", c as char)))?;
                    let i = v.int();
                    let f = v.float();
                    match c {
                        b'c' | b'C' => out.push(i as u8),
                        b's' | b'S' | b'v' => out.extend_from_slice(&(i as u16).to_le_bytes()),
                        b'n' => out.extend_from_slice(&(i as u16).to_be_bytes()),
                        b'i' | b'I' | b'l' | b'L' | b'V' => out.extend_from_slice(&(i as u32).to_le_bytes()),
                        b'N' => out.extend_from_slice(&(i as u32).to_be_bytes()),
                        b'q' | b'Q' | b'P' => out.extend_from_slice(&(i as u64).to_le_bytes()),
                        b'J' => out.extend_from_slice(&(i as u64).to_be_bytes()),
                        b'f' | b'g' => out.extend_from_slice(&(f as f32).to_le_bytes()),
                        b'G' => out.extend_from_slice(&(f as f32).to_be_bytes()),
                        b'd' | b'e' => out.extend_from_slice(&f.to_le_bytes()),
                        b'E' => out.extend_from_slice(&f.to_be_bytes()),
                        _ => {}
                    }
                }
            }
            other => return Err(rt::error("ValueError", &format!("Type {}: unknown format code", other as char))),
        }
    }
    if args.next().is_some() {
        eprintln!("PHP Warning: pack(): {} arguments unused", a.len() - 1);
    }
    Ok(Value::from_bytes(out))
}

/// `unpack($format, $string, $offset = 0)`: named codes `Nlen/Cflag`, numbered keys from 1.
pub fn unpack(a: &[Value]) -> R {
    let fmt = s(a, 0);
    let data = b(a, 1);
    let mut pos = arg(a, 2).int().max(0) as usize;
    if pos > data.len() {
        return Err(rt::error("ValueError", "unpack(): Argument #3 ($offset) must be contained in argument #2 ($data)"));
    }
    let mut out = Array::new();
    for (c, count, given, name) in codes(&fmt, true) {
        let key = |k: usize, many: bool| -> Key {
            if name.is_empty() {
                Key::Int(k as i64 + 1)
            } else if many {
                Key::of_str(&format!("{name}{}", k + 1))
            } else {
                Key::of_str(&name)
            }
        };
        match c {
            b'a' | b'A' | b'Z' | b'h' | b'H' => {
                let rest = data.len() - pos;
                let n = match (c, count) {
                    (b'h' | b'H', None) => rest * 2,
                    (b'h' | b'H', Some(n)) => n,
                    (_, None) => rest,
                    (_, Some(n)) => n,
                };
                let bytes_needed = if matches!(c, b'h' | b'H') { n.div_ceil(2) } else { n };
                if bytes_needed > rest {
                    eprintln!("PHP Warning: unpack(): Type {}: not enough input, need {bytes_needed}, have {rest}", c as char);
                    return Ok(Value::Bool(false));
                }
                let t = &data[pos..pos + bytes_needed];
                let v = match c {
                    b'a' => t.to_vec(),
                    b'A' => {
                        let end = t.iter().rposition(|&x| !matches!(x, 0 | b' ' | b'\t' | b'\r' | b'\n')).map_or(0, |p| p + 1);
                        t[..end].to_vec()
                    }
                    b'Z' => t[..t.iter().position(|&x| x == 0).unwrap_or(t.len())].to_vec(),
                    _ => {
                        let mut h = String::new();
                        for (k, &x) in t.iter().enumerate() {
                            let (hi, lo) = (x >> 4, x & 15);
                            let pair = if c == b'H' { [hi, lo] } else { [lo, hi] };
                            for (j, d) in pair.iter().enumerate() {
                                if k * 2 + j < n {
                                    h.push(char::from_digit(*d as u32, 16).unwrap_or('0'));
                                }
                            }
                        }
                        h.into_bytes()
                    }
                };
                out.set(key(0, false), Value::from_bytes(v));
                pos += bytes_needed;
            }
            b'x' => pos += count.unwrap_or(0),
            b'X' => pos = pos.saturating_sub(count.unwrap_or(0)),
            b'@' => pos = count.unwrap_or(0),
            c if width(c).is_some() => {
                let w = width(c).unwrap_or(1);
                let n = match count {
                    Some(n) => n,
                    None => (data.len() - pos) / w,
                };
                // PHP: a name with a count other than 1 (or `*`) numbers its keys
                let many = given && count != Some(1);
                for k in 0..n {
                    if pos + w > data.len() {
                        eprintln!("PHP Warning: unpack(): Type {}: not enough input, need {w}, have {}", c as char, data.len() - pos);
                        return Ok(Value::Bool(false));
                    }
                    let t = &data[pos..pos + w];
                    let arr = |n: usize| -> [u8; 8] {
                        let mut x = [0u8; 8];
                        x[..n].copy_from_slice(&t[..n]);
                        x
                    };
                    let v = match c {
                        b'c' => Value::Int(t[0] as i8 as i64),
                        b'C' => Value::Int(t[0] as i64),
                        b's' => Value::Int(i16::from_le_bytes([t[0], t[1]]) as i64),
                        b'S' | b'v' => Value::Int(u16::from_le_bytes([t[0], t[1]]) as i64),
                        b'n' => Value::Int(u16::from_be_bytes([t[0], t[1]]) as i64),
                        b'i' | b'l' => Value::Int(i32::from_le_bytes([t[0], t[1], t[2], t[3]]) as i64),
                        b'I' | b'L' | b'V' => Value::Int(u32::from_le_bytes([t[0], t[1], t[2], t[3]]) as i64),
                        b'N' => Value::Int(u32::from_be_bytes([t[0], t[1], t[2], t[3]]) as i64),
                        b'q' | b'Q' | b'P' => Value::Int(i64::from_le_bytes(arr(8))),
                        b'J' => Value::Int(i64::from_be_bytes(arr(8))),
                        b'f' | b'g' => Value::Float(f32::from_le_bytes([t[0], t[1], t[2], t[3]]) as f64),
                        b'G' => Value::Float(f32::from_be_bytes([t[0], t[1], t[2], t[3]]) as f64),
                        b'd' | b'e' => Value::Float(f64::from_le_bytes(arr(8))),
                        b'E' => Value::Float(f64::from_be_bytes(arr(8))),
                        _ => NULL,
                    };
                    out.set(key(k, many), v);
                    pos += w;
                }
            }
            other => return Err(rt::error("ValueError", &format!("Type {}: unknown format code", other as char))),
        }
    }
    Ok(Value::from(out))
}
