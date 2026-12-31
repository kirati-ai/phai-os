//! `echo`, `printf`, `yes`, `true`, `false`, `seq`, `basename`, `dirname`, `expr`, `test`, `[`.

use crate::regex::{How, Regex};
use crate::util::{bytes, folder_of, last_name, missing, options, os, say, set_thai, shown, Out};
use std::ffi::{OsStr, OsString};

pub fn yes_true(_: &[OsString]) -> Result<i32, i32> {
    Ok(0)
}
pub fn no_false(_: &[OsString]) -> Result<i32, i32> {
    Ok(1)
}

/// `--help` alone asks for help; anything else is this command's own to say.
fn only_help(cmd: &str, args: &[OsString]) -> bool {
    let a: Vec<&[u8]> = args.iter().map(|a| bytes(a)).collect();
    if matches!(a[..], [b"--help", b"--th"] | [b"--th", b"--help"]) {
        set_thai();
        crate::help::show(cmd);
        return true;
    }
    if matches!(a[..], [b"--help"]) {
        crate::help::show(cmd);
        return true;
    }
    false
}

/// What a backslash stands for: the bytes, how much was read, and whether it was `\c` (nothing more is written).
/// `zero`: octal is `\0NNN` (`%b`, `echo -e`), else `\NNN`.
fn escape(s: &[u8], zero: bool) -> (Vec<u8>, usize, bool) {
    let Some(&c) = s.get(1) else { return (vec![b'\\'], 1, false) };
    let one = |b: u8| (vec![b], 2, false);
    match c {
        b'a' => one(7),
        b'b' => one(8),
        b'e' => one(27),
        b'f' => one(12),
        b'n' => one(10),
        b'r' => one(13),
        b't' => one(9),
        b'v' => one(11),
        b'\\' => one(b'\\'),
        b'c' => (Vec::new(), 2, true),
        b'x' if s.get(2).is_some_and(u8::is_ascii_hexdigit) => {
            let n = s[2..].iter().take(2).take_while(|b| b.is_ascii_hexdigit()).count();
            let v = s[2..2 + n].iter().fold(0u32, |a, &b| a * 16 + char::from(b).to_digit(16).unwrap_or(0));
            (vec![v as u8], 2 + n, false)
        }
        b'0'..=b'7' => {
            let from = if zero && c == b'0' { 2 } else { 1 };
            let n = s[from..].iter().take(3).take_while(|b| (b'0'..=b'7').contains(b)).count();
            let v = s[from..from + n].iter().fold(0u32, |a, &b| a * 8 + u32::from(b - b'0'));
            (vec![v as u8], from + n, false)
        }
        _ => (vec![b'\\', c], 2, false),
    }
}

/// All of `s` with its backslashes read; true when a `\c` ended it.
fn unescape(s: &[u8], out: &mut Vec<u8>) -> bool {
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'\\' {
            let (b, n, end) = escape(&s[i..], true);
            out.extend(b);
            i += n;
            if end {
                return true;
            }
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    false
}

pub fn echo(args: &[OsString]) -> Result<i32, i32> {
    let (mut newline, mut read, mut i) = (true, false, 0);
    while let Some(a) = args.get(i).map(|a| bytes(a)) {
        if a.len() < 2 || a[0] != b'-' || !a[1..].iter().all(|c| b"neE".contains(c)) {
            break;
        }
        for c in &a[1..] {
            match c {
                b'n' => newline = false,
                b'e' => read = true,
                _ => read = false,
            }
        }
        i += 1;
    }
    let mut out = Out::new("echo");
    for (k, a) in args[i..].iter().enumerate() {
        if k > 0 {
            out.put(b" ");
        }
        if read {
            let mut v = Vec::new();
            let end = unescape(bytes(a), &mut v);
            out.put(&v);
            if end {
                return Ok(out.done(0));
            }
        } else {
            out.put(bytes(a));
        }
    }
    if newline {
        out.put(b"\n");
    }
    Ok(out.done(0))
}

/// One `%` of a format.
#[derive(Default)]
pub struct Spec {
    pub left: bool,
    pub plus: bool,
    pub space: bool,
    pub alt: bool,
    pub zero: bool,
    pub width: usize,
    pub precision: Option<usize>,
}

impl Spec {
    pub fn pad(&self, sign: &str, body: &[u8], number: bool) -> Vec<u8> {
        let len = sign.len() + body.len();
        let fill = self.width.saturating_sub(len);
        let mut v = Vec::new();
        if self.left {
            v.extend_from_slice(sign.as_bytes());
            v.extend_from_slice(body);
            v.resize(v.len() + fill, b' ');
        } else if self.zero && number {
            v.extend_from_slice(sign.as_bytes());
            v.resize(v.len() + fill, b'0');
            v.extend_from_slice(body);
        } else {
            v.resize(fill, b' ');
            v.extend_from_slice(sign.as_bytes());
            v.extend_from_slice(body);
        }
        v
    }

    pub fn sign(&self, minus: bool) -> &'static str {
        match (minus, self.plus, self.space) {
            (true, ..) => "-",
            (_, true, _) => "+",
            (_, _, true) => " ",
            _ => "",
        }
    }

    pub fn int(&self, kind: u8, v: i128) -> Vec<u8> {
        let n = v.unsigned_abs();
        let mut d = match kind {
            b'o' => format!("{n:o}"),
            b'x' => format!("{n:x}"),
            b'X' => format!("{n:X}"),
            _ => n.to_string(),
        };
        if self.precision == Some(0) && n == 0 {
            d.clear();
        }
        if let Some(p) = self.precision {
            d = format!("{}{d}", "0".repeat(p.saturating_sub(d.len())));
        }
        let mut sign = if matches!(kind, b'd' | b'i') { self.sign(v < 0).to_string() } else { String::new() };
        if self.alt && n != 0 {
            match kind {
                b'x' => sign.push_str("0x"),
                b'X' => sign.push_str("0X"),
                b'o' if !d.starts_with('0') => d.insert(0, '0'),
                _ => {}
            }
        }
        let no_zero = Spec { zero: self.zero && self.precision.is_none(), ..*self };
        no_zero.pad(&sign, d.as_bytes(), true)
    }

    pub fn float(&self, kind: u8, v: f64) -> Vec<u8> {
        let sign = self.sign(v.is_sign_negative() && !v.is_nan());
        let up = kind.is_ascii_uppercase();
        let a = v.abs();
        if !a.is_finite() {
            let s = if a.is_nan() { "nan" } else { "inf" };
            return Spec { zero: false, ..*self }.pad(sign, if up { s.to_uppercase() } else { s.into() }.as_bytes(), false);
        }
        let s = number(a, kind, self.precision, self.alt);
        self.pad(sign, s.as_bytes(), true)
    }
}

/// A number above 0 as C's `%e`, `%f` and `%g` write it.
pub fn number(a: f64, kind: u8, precision: Option<usize>, alt: bool) -> String {
    let p = precision.unwrap_or(6).min(1000);
    let exp = |a: f64, p: usize| {
        let s = format!("{a:.p$e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let e: i32 = e.parse().unwrap_or(0);
        (m.to_string(), e)
    };
    let write = |m: &str, e: i32| format!("{m}{}{}{:02}", if alt && !m.contains('.') { "." } else { "" }, if e < 0 { "e-" } else { "e+" }, e.abs());
    let s = match kind.to_ascii_lowercase() {
        b'e' => {
            let (m, e) = exp(a, p);
            write(&m, e)
        }
        b'f' => format!("{a:.p$}{}", if alt && p == 0 { "." } else { "" }),
        _ => {
            let p = p.max(1);
            let (m, e) = if a == 0.0 { (String::new(), 0) } else { exp(a, p - 1) };
            let trim = |s: String| if alt || !s.contains('.') { s } else { s.trim_end_matches('0').trim_end_matches('.').to_string() };
            if e < -4 || e >= p as i32 {
                write(&trim(m), e)
            } else {
                trim(format!("{a:.*}", (p as i32 - 1 - e).max(0) as usize))
            }
        }
    };
    if kind.is_ascii_uppercase() {
        s.to_uppercase()
    } else {
        s
    }
}

/// A number as C reads it (`0x1f`, `017`, `-5`), or `'a` for a character's own; what is wrong with it, said.
fn integer(s: &[u8]) -> (i128, bool) {
    if let [b'\'' | b'"', rest @ ..] = s {
        return match rest {
            [] => (0, true),
            r => {
                let (c, _) = crate::regex::next(r);
                (i128::from(if c >= 0x11_0000 { c - 0x11_0000 } else { c }), true)
            }
        };
    }
    let t = String::from_utf8_lossy(s);
    let t = t.trim_start();
    let (minus, d) = match t.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (radix, d) = match d.as_bytes() {
        [b'0', b'x' | b'X', ..] => (16, &d[2..]),
        [b'0', _, ..] => (8, &d[1..]),
        _ => (10, d),
    };
    let n = d.chars().take_while(|c| c.is_digit(radix)).count();
    let v = d[..n].chars().fold(0i128, |a, c| (a * i128::from(radix) + i128::from(c.to_digit(radix).unwrap_or(0))).min(1 << 100));
    let good = n > 0 && n == d.len();
    (if minus { -v } else { v }, good)
}

fn real(s: &[u8]) -> (f64, bool) {
    if matches!(s.first(), Some(b'\'' | b'"')) || s.starts_with(b"0x") {
        let (v, ok) = integer(s);
        return (v as f64, ok);
    }
    let t = String::from_utf8_lossy(s);
    let t = t.trim_start();
    let n = float_long(t.as_bytes());
    (t[..n].parse().unwrap_or(0.0), n > 0 && n == t.len())
}

/// How much of the text's beginning is a number.
pub fn float_long(b: &[u8]) -> usize {
    let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let low = b[i..].iter().take(8).map(u8::to_ascii_lowercase).collect::<Vec<_>>();
    for w in [&b"infinity"[..], b"inf", b"nan"] {
        if low.starts_with(w) {
            return i + w.len();
        }
    }
    let run = |b: &[u8]| b.iter().take_while(|c| c.is_ascii_digit()).count();
    let a = run(&b[i..]);
    i += a;
    let mut f = 0;
    if b.get(i) == Some(&b'.') {
        f = run(&b[i + 1..]);
        if a + f > 0 {
            i += 1 + f;
        }
    }
    if a + f == 0 {
        return 0;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let s = usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        let e = run(&b[(i + 1 + s).min(b.len())..]);
        if e > 0 {
            i += 1 + s + e;
        }
    }
    i
}

pub fn printf(args: &[OsString]) -> Result<i32, i32> {
    if only_help("printf", args) {
        return Ok(0);
    }
    let args = if args.first().is_some_and(|a| a == "--") { &args[1..] } else { args };
    let Some(form) = args.first() else { return Err(missing("printf")) };
    let form = bytes(form);
    let mut rest = args[1..].iter().map(|a| bytes(a));
    let mut left = args.len() - 1;
    let mut out = Out::new("printf");
    let mut code = 0;
    loop {
        let before = left;
        let mut i = 0;
        while i < form.len() {
            match form[i] {
                b'\\' => {
                    let (b, n, end) = escape(&form[i..], false);
                    out.put(&b);
                    i += n;
                    if end {
                        return Ok(out.done(code));
                    }
                }
                b'%' if form.get(i + 1) == Some(&b'%') => {
                    out.put(b"%");
                    i += 2;
                }
                b'%' => {
                    i += 1;
                    let mut s = Spec::default();
                    while let Some(c) = form.get(i) {
                        match c {
                            b'-' => s.left = true,
                            b'+' => s.plus = true,
                            b' ' => s.space = true,
                            b'#' => s.alt = true,
                            b'0' => s.zero = true,
                            _ => break,
                        }
                        i += 1;
                    }
                    let mut arg = || {
                        left = left.saturating_sub(1);
                        rest.next()
                    };
                    let mut wrong = |a: &[u8]| {
                        say("printf", &format!("not a number: '{}'", shown(a)));
                        code = 1;
                    };
                    // the width, then the precision: digits, or `*` for one of the words
                    for precision in [false, true] {
                        if precision {
                            if form.get(i) != Some(&b'.') {
                                break;
                            }
                            i += 1;
                        }
                        let mut v = 0i64;
                        if form.get(i) == Some(&b'*') {
                            i += 1;
                            let a = arg().unwrap_or(b"0");
                            let (n, ok) = integer(a);
                            if !ok {
                                wrong(a);
                            }
                            v = n.clamp(-1_000_000, 1_000_000) as i64;
                        }
                        while let Some(d) = form.get(i).filter(|c| c.is_ascii_digit()) {
                            v = (v * 10 + i64::from(d - b'0')).min(1_000_000);
                            i += 1;
                        }
                        if precision {
                            s.precision = usize::try_from(v).ok();
                        } else {
                            s.left |= v < 0;
                            s.width = v.unsigned_abs() as usize;
                        }
                    }
                    while form.get(i).is_some_and(|c| b"hlLqjzt".contains(c)) {
                        i += 1;
                    }
                    let Some(&k) = form.get(i) else {
                        out.flush();
                        say("printf", "the format ends in the middle of a %");
                        return Ok(1);
                    };
                    i += 1;
                    match k {
                        b'd' | b'i' | b'o' | b'u' | b'x' | b'X' => {
                            // none left is 0; an empty one is not a number
                            let a = arg().unwrap_or(b"0");
                            let (v, ok) = integer(a);
                            let fits = if matches!(k, b'd' | b'i') { i64::try_from(v).is_ok() } else { v < 1 << 64 };
                            if !ok || !fits {
                                wrong(a);
                            }
                            let v = if matches!(k, b'd' | b'i') { v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) } else { i128::from(v.min((1 << 64) - 1) as u64) };
                            out.put(&s.int(k, v));
                        }
                        b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => {
                            let a = arg().unwrap_or(b"0");
                            let (v, ok) = real(a);
                            if !ok {
                                wrong(a);
                            }
                            out.put(&s.float(k, v));
                        }
                        b'c' => {
                            // an empty word's first byte is the NUL that ends it
                            let a = arg().filter(|a| !a.is_empty()).unwrap_or(b"\0");
                            out.put(&s.pad("", &a[..1], false));
                        }
                        b's' => {
                            let a = arg().unwrap_or(b"");
                            out.put(&s.pad("", &a[..s.precision.unwrap_or(usize::MAX).min(a.len())], false));
                        }
                        b'b' => {
                            let mut v = Vec::new();
                            let end = unescape(arg().unwrap_or(b""), &mut v);
                            v.truncate(s.precision.unwrap_or(usize::MAX));
                            out.put(&s.pad("", &v, false));
                            if end {
                                return Ok(out.done(code));
                            }
                        }
                        k => {
                            out.flush();
                            say("printf", &format!("%{} is not known", shown(&[k])));
                            return Ok(1);
                        }
                    }
                }
                c => {
                    out.put(&[c]);
                    i += 1;
                }
            }
        }
        // used again while there is more, as long as it takes some
        if left == 0 || left == before {
            break;
        }
    }
    Ok(out.done(code))
}

pub fn yes(args: &[OsString]) -> Result<i32, i32> {
    if only_help("yes", args) {
        return Ok(0);
    }
    let mut l = args.iter().map(|a| bytes(a)).collect::<Vec<_>>().join(&b' ');
    if args.is_empty() {
        l = b"y".to_vec();
    }
    l.push(b'\n');
    let many = l.repeat((16 * 1024 / l.len()).max(1));
    let mut out = Out::new("yes");
    loop {
        out.put(&many);
        out.flush();
    }
}

pub fn seq(args: &[OsString]) -> Result<i32, i32> {
    // numbers may be below 0: they are not options
    let mut a = args.to_vec();
    if let Some(i) = a.iter().position(|x| bytes(x).len() > 1 && bytes(x)[0] == b'-' && matches!(bytes(x)[1], b'0'..=b'9' | b'.')) {
        a.insert(i, "--".into());
    }
    let p = options("seq", &a, &crate::util::Spec { short: "ws:", long: &[("equal-width", 'w'), ("separator=", 's')], first: true })?;
    let v: Vec<&[u8]> = p.rest.iter().map(|x| bytes(x)).filter(|x| *x != b"--").collect();
    let (first, by, last) = match v[..] {
        [l] => (&b"1"[..], &b"1"[..], l),
        [f, l] => (f, &b"1"[..], l),
        [f, b, l] => (f, b, l),
        _ => return Err(missing("seq")),
    };
    // counted in whole steps of the smallest place written: 0.1 ten times is 1
    let num = |s: &[u8]| -> Result<(f64, usize), i32> {
        let (x, ok) = real(s);
        if !ok || !x.is_finite() {
            say("seq", &format!("not a number: '{}'", shown(s)));
            return Err(1);
        }
        let f = s.iter().position(|&c| c == b'.').map_or(0, |i| s[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count());
        Ok((x, f))
    };
    let ((first_n, a), (by_n, b), (last_n, c)) = (num(first)?, num(by)?, num(last)?);
    let shown_places = a.max(b);
    let places = shown_places.max(c);
    if by_n == 0.0 {
        say("seq", "a step of 0 never ends");
        return Ok(1);
    }
    let all = places.min(15);
    let ten = 10f64.powi(all as i32);
    let whole = |x: f64| (x * ten).round() as i128;
    let (mut n, b, l) = (whole(first_n), whole(by_n), whole(last_n));
    let places = shown_places.min(15);
    let write = |n: i128| {
        let n = n / 10i128.pow((all - places) as u32);
        if places == 0 {
            return n.to_string();
        }
        let t = 10i128.pow(places as u32);
        format!("{}{}.{:0w$}", if n < 0 { "-" } else { "" }, n.abs() / t, n.abs() % t, w = places)
    };
    let sep = p.value('s').unwrap_or(b"\n").to_vec();
    let wide = if p.has('w') { write(n).len().max(write(l).len()) } else { 0 };
    let mut out = Out::new("seq");
    let mut any = false;
    while if b > 0 { n <= l } else { n >= l } {
        if any {
            out.put(&sep);
        }
        any = true;
        let s = write(n);
        if s.len() < wide {
            let (sign, d) = s.strip_prefix('-').map_or(("", &s[..]), |d| ("-", d));
            out.put(format!("{sign}{}{d}", "0".repeat(wide - s.len())).as_bytes());
        } else {
            out.put(s.as_bytes());
        }
        n += b;
    }
    if any {
        out.put(b"\n");
    }
    Ok(out.done(0))
}

pub fn basename(args: &[OsString]) -> Result<i32, i32> {
    let p = options("basename", args, &crate::util::Spec { short: "as:z", long: &[("multiple", 'a'), ("suffix=", 's'), ("zero", 'z')], first: true })?;
    let many = p.has('a') || p.has('s');
    if p.rest.is_empty() || (!many && p.rest.len() > 2) {
        return Err(missing("basename"));
    }
    let cut = if many { p.value('s') } else { p.rest.get(1).map(|s| bytes(s)) };
    let mut out = Out::new("basename");
    for f in if many { &p.rest[..] } else { &p.rest[..1] } {
        let n = last_name(bytes(f));
        let n = cut.filter(|c| c.len() < n.len()).and_then(|c| n.strip_suffix(c)).unwrap_or(n);
        out.put(n);
        out.put(if p.has('z') { b"\0" } else { b"\n" });
    }
    Ok(out.done(0))
}

pub fn dirname(args: &[OsString]) -> Result<i32, i32> {
    let p = options("dirname", args, &crate::util::Spec { short: "z", long: &[("zero", 'z')], first: true })?;
    if p.rest.is_empty() {
        return Err(missing("dirname"));
    }
    let mut out = Out::new("dirname");
    for f in &p.rest {
        out.put(folder_of(bytes(f)));
        out.put(if p.has('z') { b"\0" } else { b"\n" });
    }
    Ok(out.done(0))
}

/// `test`'s reading of its words, by POSIX: how many there are decides first what each is.
struct Test<'a> {
    w: &'a [&'a [u8]],
    at: usize,
    cmd: &'static str,
}

type Answer = Result<bool, String>;

fn whole(s: &[u8]) -> Result<i128, String> {
    let t = std::str::from_utf8(s).ok().map(str::trim);
    t.and_then(|t| t.strip_prefix('+').filter(|t| !t.starts_with('-')).unwrap_or(t).parse().ok()).ok_or_else(|| format!("not a number: '{}'", shown(s)))
}

fn two(op: &[u8]) -> bool {
    matches!(op, b"=" | b"==" | b"!=" | b"<" | b">" | b"-eq" | b"-ne" | b"-lt" | b"-le" | b"-gt" | b"-ge" | b"-nt" | b"-ot" | b"-ef")
}

fn one(op: &[u8]) -> bool {
    matches!(op, [b'-', c] if b"bcdefghkLnpOGrsStuwxz".contains(c))
}

fn binary(a: &[u8], op: &[u8], b: &[u8]) -> Answer {
    use phai_sys::at::Dir;
    let st = |p: &[u8]| Dir::HERE.stat(&os(p), true).ok();
    Ok(match op {
        b"=" | b"==" => a == b,
        b"!=" => a != b,
        b"<" => a < b,
        b">" => a > b,
        b"-eq" => whole(a)? == whole(b)?,
        b"-ne" => whole(a)? != whole(b)?,
        b"-lt" => whole(a)? < whole(b)?,
        b"-le" => whole(a)? <= whole(b)?,
        b"-gt" => whole(a)? > whole(b)?,
        b"-ge" => whole(a)? >= whole(b)?,
        b"-ef" => matches!((st(a), st(b)), (Some(x), Some(y)) if x.id() == y.id()),
        _ => {
            let (x, y) = (st(a).map(|s| (s.mtime.sec, s.mtime.nsec)), st(b).map(|s| (s.mtime.sec, s.mtime.nsec)));
            if op == b"-nt" {
                x > y
            } else {
                x < y
            }
        }
    })
}

fn unary(op: &[u8], a: &[u8]) -> Answer {
    use phai_sys::at::{self, Dir};
    let c = op[1];
    match c {
        b'n' => return Ok(!a.is_empty()),
        b'z' => return Ok(a.is_empty()),
        b't' => {
            use std::io::IsTerminal;
            return Ok(match whole(a)? {
                0 => std::io::stdin().is_terminal(),
                1 => std::io::stdout().is_terminal(),
                2 => std::io::stderr().is_terminal(),
                n => Dir::HERE.open(OsStr::new(&format!("/proc/self/fd/{n}")), at::O_RDONLY | at::O_NOCTTY | at::O_NONBLOCK, 0).is_ok_and(|f| f.is_terminal()),
            });
        }
        _ => {}
    }
    let name = os(a);
    if let Some(m) = match c {
        b'r' => Some(4),
        b'w' => Some(2),
        b'x' => Some(1),
        _ => None,
    } {
        return Ok(!a.is_empty() && Dir::HERE.may(&name, m));
    }
    let Ok(s) = Dir::HERE.stat(&name, !matches!(c, b'h' | b'L')) else { return Ok(false) };
    let who = phai_sys::procs::who();
    Ok(match c {
        b'b' => s.kind() == at::S_IFBLK,
        b'c' => s.kind() == at::S_IFCHR,
        b'd' => s.is_dir(),
        b'f' => s.is_file(),
        b'p' => s.kind() == at::S_IFIFO,
        b'S' => s.kind() == at::S_IFSOCK,
        b'h' | b'L' => s.is_link(),
        b's' => s.size > 0,
        b'u' => s.mode & 0o4000 != 0,
        b'g' => s.mode & 0o2000 != 0,
        b'k' => s.mode & 0o1000 != 0,
        b'O' => s.uid == who.1,
        b'G' => s.gid == who.3,
        _ => true,
    })
}

impl<'a> Test<'a> {
    fn left(&self) -> &'a [&'a [u8]] {
        &self.w[self.at..]
    }

    fn all(&mut self) -> Answer {
        match self.w {
            [] => Ok(false),
            [a] => Ok(!a.is_empty()),
            [b"!", a] => Ok(a.is_empty()),
            [op, a] if one(op) => unary(op, a),
            [a, _] => Err(format!("'{}' is no question", shown(a))),
            [a, op, b] if two(op) => binary(a, op, b),
            [b"!", a, b] => Test { w: &[a, b], at: 0, cmd: self.cmd }.all().map(|v| !v),
            [b"(", a, b")"] => Ok(!a.is_empty()),
            [b"!", a, op, b] if two(op) => binary(a, op, b).map(|v| !v),
            _ => {
                let v = self.or()?;
                match self.left().first() {
                    None => Ok(v),
                    Some(w) => Err(format!("'{}' was not looked for", shown(w))),
                }
            }
        }
    }
    fn or(&mut self) -> Answer {
        let mut v = self.and()?;
        while self.left().first() == Some(&&b"-o"[..]) {
            self.at += 1;
            v |= self.and()?;
        }
        Ok(v)
    }
    fn and(&mut self) -> Answer {
        let mut v = self.not()?;
        while self.left().first() == Some(&&b"-a"[..]) {
            self.at += 1;
            v &= self.not()?;
        }
        Ok(v)
    }
    fn not(&mut self) -> Answer {
        match self.left() {
            [] => Err("a word is missing".into()),
            [a, op, b, ..] if two(op) => {
                self.at += 3;
                binary(a, op, b)
            }
            [b"!", _, ..] => {
                self.at += 1;
                if self.at > 1000 {
                    return Err("too many !".into());
                }
                self.not().map(|v| !v)
            }
            [b"(", _, ..] => {
                self.at += 1;
                let v = self.or()?;
                if self.left().first() != Some(&&b")"[..]) {
                    return Err("( without )".into());
                }
                self.at += 1;
                Ok(v)
            }
            [op, a, ..] if one(op) => {
                self.at += 2;
                unary(op, a)
            }
            [a, ..] => {
                self.at += 1;
                Ok(!a.is_empty())
            }
        }
    }
}

fn ask_test(cmd: &'static str, w: &[&[u8]]) -> i32 {
    // ( in ( in ( without end would be a stack without end
    if w.iter().filter(|x| **x == b"(").count() > 500 {
        say(cmd, "too many (");
        return 2;
    }
    match (Test { w, at: 0, cmd }).all() {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            say(cmd, &e);
            2
        }
    }
}

pub fn test(args: &[OsString]) -> Result<i32, i32> {
    Ok(ask_test("test", &args.iter().map(|a| bytes(a)).collect::<Vec<_>>()))
}

pub fn bracket(args: &[OsString]) -> Result<i32, i32> {
    if only_help("[", args) {
        return Ok(0);
    }
    let w: Vec<&[u8]> = args.iter().map(|a| bytes(a)).collect();
    match w.split_last() {
        Some((&b"]", w)) => Ok(ask_test("[", w)),
        _ => {
            say("[", "] is missing at the end");
            Ok(2)
        }
    }
}

/// `expr`'s words, by how tightly they hold.
struct Expr<'a> {
    w: &'a [&'a [u8]],
    at: usize,
    deep: u32,
}

const TIGHT: [&[&[u8]]; 5] = [&[b"|"], &[b"&"], &[b"=", b"==", b">", b">=", b"<", b"<=", b"!="], &[b"+", b"-"], &[b"*", b"/", b"%"]];

impl Expr<'_> {
    fn nothing(v: &[u8]) -> bool {
        v.is_empty() || whole(v) == Ok(0)
    }

    fn level(&mut self, l: usize) -> Result<Vec<u8>, String> {
        if l == TIGHT.len() {
            return self.matches();
        }
        let mut a = self.level(l + 1)?;
        while let Some(op) = self.w.get(self.at).copied().filter(|o| TIGHT[l].contains(o)) {
            self.at += 1;
            let b = self.level(l + 1)?;
            let yes = |v: bool| if v { b"1".to_vec() } else { b"0".to_vec() };
            a = match op {
                b"|" if !Self::nothing(&a) => a,
                b"|" if !Self::nothing(&b) => b,
                b"|" => b"0".to_vec(),
                b"&" if !Self::nothing(&a) && !Self::nothing(&b) => a,
                b"&" => b"0".to_vec(),
                b"=" | b"==" | b">" | b">=" | b"<" | b"<=" | b"!=" => {
                    let o = match (whole(&a), whole(&b)) {
                        (Ok(x), Ok(y)) => x.cmp(&y),
                        _ => a.cmp(&b),
                    };
                    yes(match op {
                        b"=" | b"==" => o.is_eq(),
                        b"!=" => o.is_ne(),
                        b">" => o.is_gt(),
                        b">=" => o.is_ge(),
                        b"<" => o.is_lt(),
                        _ => o.is_le(),
                    })
                }
                _ => {
                    let (x, y) = (whole(&a)?, whole(&b)?);
                    if y == 0 && matches!(op, b"/" | b"%") {
                        return Err("divided by 0".into());
                    }
                    let r = match op {
                        b"+" => x.checked_add(y),
                        b"-" => x.checked_sub(y),
                        b"*" => x.checked_mul(y),
                        b"/" => x.checked_div(y),
                        _ => x.checked_rem(y),
                    };
                    r.ok_or("too large a number")?.to_string().into_bytes()
                }
            };
        }
        Ok(a)
    }

    fn matches(&mut self) -> Result<Vec<u8>, String> {
        let mut a = self.word()?;
        while self.w.get(self.at) == Some(&&b":"[..]) {
            self.at += 1;
            let p = self.word()?;
            a = Self::regex(&a, &p)?;
        }
        Ok(a)
    }

    fn regex(a: &[u8], p: &[u8]) -> Result<Vec<u8>, String> {
        // at the beginning always
        let mut r = Regex::new(p, How::default())?;
        let m = r.find(a, 0, true)?.filter(|m| m[0].is_some_and(|s| s.0 == 0));
        Ok(match (m, r.groups) {
            (Some(m), 1..) => m[1].map_or(Vec::new(), |(x, y)| a[x..y].to_vec()),
            (None, 1..) => Vec::new(),
            (Some(m), _) => String::from_utf8_lossy(&a[..m[0].map_or(0, |s| s.1)]).chars().count().to_string().into_bytes(),
            (None, _) => b"0".to_vec(),
        })
    }

    fn word(&mut self) -> Result<Vec<u8>, String> {
        self.deep += 1;
        if self.deep > 2000 {
            return Err("too long".into());
        }
        let Some(&w) = self.w.get(self.at) else { return Err("a word is missing".into()) };
        self.at += 1;
        let more = self.at < self.w.len();
        match w {
            b"(" => {
                let v = self.level(0)?;
                if self.w.get(self.at) != Some(&&b")"[..]) {
                    return Err("( without )".into());
                }
                self.at += 1;
                Ok(v)
            }
            b"length" if more => Ok(String::from_utf8_lossy(&self.word()?).chars().count().to_string().into_bytes()),
            b"match" if more => {
                let (a, p) = (self.word()?, self.word()?);
                Self::regex(&a, &p)
            }
            b"index" if more => {
                let (a, c) = (self.word()?, self.word()?);
                let (a, c) = (crate::regex::decode(&a), crate::regex::decode(&c));
                Ok(a.iter().position(|x| c.contains(x)).map_or(0, |i| i + 1).to_string().into_bytes())
            }
            b"substr" if more => {
                let (a, f, n) = (self.word()?, self.word()?, self.word()?);
                let (Ok(f), Ok(n)) = (whole(&f), whole(&n)) else { return Ok(Vec::new()) };
                if f < 1 || n < 1 {
                    return Ok(Vec::new());
                }
                let mut v = Vec::new();
                let (mut at, mut k) = (0, 1i128);
                while at < a.len() && k < f.saturating_add(n) {
                    let l = crate::regex::next(&a[at..]).1;
                    if k >= f {
                        v.extend_from_slice(&a[at..at + l]);
                    }
                    at += l;
                    k += 1;
                }
                Ok(v)
            }
            b")" => Err(") was not looked for".into()),
            w => Ok(w.to_vec()),
        }
    }
}

pub fn expr(args: &[OsString]) -> Result<i32, i32> {
    if only_help("expr", args) {
        return Ok(0);
    }
    let w: Vec<&[u8]> = args.iter().map(|a| bytes(a)).collect();
    let w = if w.first() == Some(&&b"--"[..]) { &w[1..] } else { &w[..] };
    if w.is_empty() {
        return Err(missing("expr"));
    }
    let mut e = Expr { w, at: 0, deep: 0 };
    let r = e.level(0).and_then(|v| match w.get(e.at) {
        None => Ok(v),
        Some(x) => Err(format!("'{}' was not looked for", shown(x))),
    });
    match r {
        Ok(v) => {
            let mut out = Out::new("expr");
            out.line(&v);
            Ok(out.done(i32::from(Expr::nothing(&v))))
        }
        Err(e) => {
            say("expr", &e);
            Ok(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_c_writes_them() {
        let f = |v: f64, k: u8, p: Option<usize>| number(v, k, p, false);
        assert_eq!(f(3.14159, b'f', Some(2)), "3.14");
        assert_eq!(f(1234567.0, b'e', None), "1.234567e+06");
        assert_eq!(f(0.0001, b'g', None), "0.0001");
        assert_eq!(f(0.00001, b'g', None), "1e-05");
        assert_eq!(f(1e6, b'g', None), "1e+06");
        assert_eq!(f(100000.0, b'g', None), "100000");
        assert_eq!(f(0.0, b'g', None), "0");
        assert_eq!(f(999999.5, b'g', None), "1e+06");
        assert_eq!(f(0.1, b'g', Some(17)), "0.10000000000000001");
        assert_eq!((integer(b"0x1f"), integer(b"017"), integer(b"-5"), integer(b"'A"), integer(b"5x")), ((31, true), (15, true), (-5, true), (65, true), (5, false)));
        for (s, n) in [("1.5e3x", 5), ("1e", 1), (".5", 2), (".", 0), ("-", 0), ("+1.", 3), ("inf", 3), ("abc", 0), ("1e+", 1)] {
            assert_eq!(float_long(s.as_bytes()), n, "{s}");
        }
    }

    #[test]
    fn expressions() {
        let e = |s: &str| {
            let w: Vec<&[u8]> = s.split(' ').map(str::as_bytes).collect();
            let mut e = Expr { w: &w, at: 0, deep: 0 };
            String::from_utf8(e.level(0).unwrap_or_else(|x| format!("!{x}").into_bytes())).unwrap()
        };
        assert_eq!(e("1 + 2 * 3"), "7");
        assert_eq!(e("( 1 + 2 ) * 3"), "9");
        assert_eq!(e("abc : a\\(.\\)c"), "b");
        assert_eq!(e("abc : ab"), "2");
        assert_eq!(e("abc : b"), "0");
        assert_eq!(e("0 | 5"), "5");
        assert_eq!(e("1 & 0"), "0");
        assert_eq!(e("10 < 9"), "0");
        assert_eq!(e("7 / 0"), "!divided by 0");
        assert_eq!(e("substr abcdef 2 3"), "bcd");
        assert_eq!(e("index abc c"), "3");
    }
}
