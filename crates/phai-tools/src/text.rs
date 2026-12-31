//! `cut`, `tr`, `sort`, `uniq`, `paste`, `comm`, `nl`, `tac`: lines and characters.

use super::ls::by_version;
use super::read::{open, piece};
use crate::regex::{decode, next, Kind};
use super::say::float_long;
use crate::util::*;
use std::cmp::Ordering;
use std::ffi::OsString;
use std::io::{self, BufReader, Read};

/// Lines of a file one by one, without the byte that ends them; `ended` is false for a last one that had none.
pub struct Lines {
    from: BufReader<std::fs::File>,
    end: u8,
    pub ended: bool,
}

impl Lines {
    pub fn new(f: std::fs::File, end: u8) -> Lines {
        Lines { from: BufReader::with_capacity(64 * 1024, f), end, ended: true }
    }
    pub fn next(&mut self, line: &mut Vec<u8>) -> io::Result<bool> {
        line.clear();
        let n = io::BufRead::read_until(&mut self.from, self.end, line)?;
        self.ended = line.last() == Some(&self.end);
        if self.ended {
            line.pop();
        }
        Ok(n > 0)
    }
}

fn given(p: &Parsed) -> Vec<OsString> {
    if p.rest.is_empty() {
        vec!["-".into()]
    } else {
        p.rest.clone()
    }
}

/// `1,3-5,7-`: which, from 1. Sorted and put together.
fn list(s: &[u8]) -> Option<Vec<(usize, usize)>> {
    let num = |b: &[u8]| -> Option<usize> { std::str::from_utf8(b).ok().filter(|t| t.bytes().all(|c| c.is_ascii_digit()))?.parse().ok().filter(|&n| n > 0) };
    let mut v = Vec::new();
    for p in s.split(|&b| b == b',' || b == b' ') {
        let (a, b) = match p.iter().position(|&c| c == b'-') {
            None => (num(p)?, num(p)?),
            Some(i) => {
                let (a, b) = (&p[..i], &p[i + 1..]);
                if a.is_empty() && b.is_empty() {
                    return None;
                }
                (if a.is_empty() { 1 } else { num(a)? }, if b.is_empty() { usize::MAX } else { num(b)? })
            }
        };
        if b < a {
            return None;
        }
        v.push((a, b));
    }
    v.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in v {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    Some(out)
}

pub fn cut(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("bytes=", 'b'), ("characters=", 'c'), ("fields=", 'f'), ("delimiter=", 'd'), ("only-delimited", 's'), ("output-delimiter=", 'O'), ("complement", 'C'), ("zero-terminated", 'z')];
    let p = options("cut", args, &Spec { short: "b:c:f:d:O:snz", long, first: false })?;
    let how = p.last_of("bcf").ok_or_else(|| usage("cut", "one of -b -c -f is needed", "ต้องบอก -b -c หรือ -f อย่างหนึ่ง"))?;
    if ["b", "c", "f"].iter().filter(|c| p.last_of(c).is_some()).count() > 1 {
        return Err(usage("cut", "only one of -b -c -f", "ใช้ -b -c -f ได้ทีละอย่าง"));
    }
    let l = p.value(how).unwrap_or_default();
    let Some(mut want) = list(l) else {
        say("cut", &format!("not a list: '{}'", shown(l)));
        return Ok(1);
    };
    if p.has('C') {
        let mut not = Vec::new();
        let mut at = 1;
        for &(a, b) in &want {
            if a > at {
                not.push((at, a - 1));
            }
            at = b.saturating_add(1);
        }
        if at != usize::MAX {
            not.push((at, usize::MAX));
        }
        want = not;
    }
    let sep = p.value('d').unwrap_or(b"\t").to_vec();
    // one character, Thai too
    if sep.is_empty() || next(&sep).1 != sep.len() {
        say("cut", &format!("the separator is one character, not '{}'", shown(&sep)));
        return Ok(1);
    }
    let put_between = p.value('O').map(<[u8]>::to_vec);
    let end = if p.has('z') { 0 } else { b'\n' };
    let mut out = Out::new("cut");
    let mut code = 0;
    let mut line = Vec::new();
    for f in given(&p) {
        let r = open(&f).and_then(|h| {
            let mut from = Lines::new(h, end);
            while from.next(&mut line)? {
                if how == 'f' {
                    if !has(&line, &sep) {
                        if !p.has('s') {
                            out.put(&line);
                            out.put(&[end]);
                        }
                        continue;
                    }
                    let mut first = true;
                    let mut ranges = want.iter();
                    let mut now = ranges.next();
                    for (i, part) in split(&line, &sep).enumerate() {
                        while now.is_some_and(|r| i + 1 > r.1) {
                            now = ranges.next();
                        }
                        let Some(r) = now else { break };
                        if i + 1 >= r.0 {
                            if !first {
                                out.put(put_between.as_deref().unwrap_or(&sep));
                            }
                            first = false;
                            out.put(part);
                        }
                    }
                } else {
                    let mut first = true;
                    let place = |n: usize| -> usize {
                        // where the nth begins, in bytes
                        if how == 'b' {
                            return (n - 1).min(line.len());
                        }
                        let mut at = 0;
                        for _ in 1..n {
                            if at >= line.len() {
                                break;
                            }
                            at += next(&line[at..]).1;
                        }
                        at
                    };
                    for &(a, b) in &want {
                        let from = place(a);
                        if from >= line.len() {
                            break;
                        }
                        let to = if b == usize::MAX { line.len() } else { place(b + 1) };
                        if let (false, Some(o)) = (first, &put_between) {
                            out.put(o);
                        }
                        first = false;
                        out.put(&line[from..to]);
                    }
                }
                out.put(&[end]);
            }
            Ok(())
        });
        if let Err(e) = r {
            say_of("cut", bytes(&f), &e);
            code = 1;
        }
    }
    Ok(out.done(code))
}

fn has(line: &[u8], sep: &[u8]) -> bool {
    crate::regex::find(line, sep).is_some()
}

/// The parts of a line between a separator of one or more bytes.
pub fn split<'a>(line: &'a [u8], sep: &'a [u8]) -> impl Iterator<Item = &'a [u8]> + 'a {
    let mut rest = Some(line);
    std::iter::from_fn(move || {
        let l = rest?;
        match crate::regex::find(l, sep).filter(|_| !sep.is_empty()) {
            Some(i) => {
                rest = Some(&l[i + sep.len()..]);
                Some(&l[..i])
            }
            None => {
                rest = None;
                Some(l)
            }
        }
    })
}

/// One of `tr`'s two strings, read: characters in their order, and for the second `[x*]` how far to fill.
struct Chars {
    v: Vec<u32>,
    /// Where `[x*]` stood, and what it repeats.
    fill: Option<(usize, u32)>,
}

fn chars(s: &[u8]) -> Result<Chars, String> {
    let t = decode(s);
    // each with whether a backslash made it plain
    let mut u: Vec<(u32, bool)> = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if t[i] != u32::from(b'\\') || i + 1 == t.len() {
            u.push((t[i], false));
            i += 1;
            continue;
        }
        i += 1;
        let c = t[i];
        if (0x30..0x38).contains(&c) {
            let mut v = 0;
            let mut n = 0;
            while n < 3 && i < t.len() && (0x30..0x38).contains(&t[i]) && v * 8 + t[i] - 0x30 < 256 {
                v = v * 8 + t[i] - 0x30;
                i += 1;
                n += 1;
            }
            // a byte: above 127 it is no character of its own
            u.push((if v > 127 { 0x11_0000 + v } else { v }, true));
            continue;
        }
        i += 1;
        u.push((
            match char::from_u32(c) {
                Some('a') => 7,
                Some('b') => 8,
                Some('f') => 12,
                Some('n') => 10,
                Some('r') => 13,
                Some('t') => 9,
                Some('v') => 11,
                _ => c,
            },
            true,
        ));
    }
    let is = |i: usize, c: char| u.get(i) == Some(&(c as u32, false));
    let mut v = Vec::new();
    let mut fill = None;
    let mut i = 0;
    while i < u.len() {
        if is(i, '[') {
            if is(i + 1, ':') {
                if let Some(e) = (i + 2..u.len()).find(|&e| is(e, ':') && is(e + 1, ']')) {
                    let name: Vec<u8> = u[i + 2..e].iter().map(|c| c.0.min(255) as u8).collect();
                    let k = Kind::named(&name).ok_or_else(|| format!("no class [:{}:]", shown(&name)))?;
                    v.extend((0..128).filter(|&c| k.has(c)));
                    i = e + 2;
                    continue;
                }
            }
            if is(i + 1, '=') && is(i + 3, '=') && is(i + 4, ']') {
                v.push(u[i + 2].0);
                i += 5;
                continue;
            }
            if is(i + 2, '*') && u.len() > i + 3 {
                let n: String = u[i + 3..].iter().take_while(|c| c.0 < 128 && (c.0 as u8).is_ascii_digit()).map(|c| c.0 as u8 as char).collect();
                if is(i + 3 + n.len(), ']') {
                    let k = if n.starts_with('0') { usize::from_str_radix(&n, 8) } else { n.parse() }.unwrap_or(0);
                    if k == 0 {
                        fill = Some((v.len(), u[i + 1].0));
                    } else {
                        v.resize(v.len() + k.min(0x20_0000), u[i + 1].0);
                    }
                    i += 4 + n.len();
                    continue;
                }
            }
        }
        if is(i + 1, '-') && i + 2 < u.len() {
            let (a, b) = (u[i].0, u[i + 2].0);
            if b < a {
                return Err("a range the wrong way round".into());
            }
            v.extend(a..=b);
            i += 3;
            continue;
        }
        v.push(u[i].0);
        i += 1;
    }
    Ok(Chars { v, fill })
}

fn write_char(c: u32, out: &mut Vec<u8>) {
    match char::from_u32(c) {
        Some(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        None => out.push((c - 0x11_0000) as u8),
    }
}

pub fn tr(args: &[OsString]) -> Result<i32, i32> {
    let p = options("tr", args, &Spec { short: "cCdst", long: &[("complement", 'c'), ("delete", 'd'), ("squeeze-repeats", 's'), ("truncate-set1", 't')], first: true })?;
    let (not, delete, squeeze) = (p.last_of("cC").is_some(), p.has('d'), p.has('s'));
    let want = if delete && !squeeze || squeeze && !delete && p.rest.len() == 1 { 1 } else { 2 };
    if p.rest.len() != want {
        return Err(usage("tr", if want == 1 { "one string is needed" } else { "two strings are needed" }, if want == 1 { "ต้องมีข้อความชุดเดียว" } else { "ต้องมีข้อความสองชุด" }));
    }
    let read = |i: usize| {
        chars(bytes(&p.rest[i])).map_err(|e| {
            say("tr", &e);
            1
        })
    };
    let a = read(0)?;
    let b = if want == 2 { Some(read(1)?) } else { None };
    // ASCII, or a byte: looked up; the rest in a map
    let mut first: std::collections::HashMap<u32, usize> = std::collections::HashMap::with_capacity(a.v.len());
    // when one stands twice the last says, as every tr has it
    a.v.iter().enumerate().for_each(|(i, &c)| {
        first.insert(c, i);
    });
    let mut second = b.as_ref().map(|b| b.v.clone()).unwrap_or_default();
    if let Some((at, c)) = b.as_ref().and_then(|b| b.fill) {
        let more = if not { 256 } else { a.v.len() }.saturating_sub(second.len());
        second.splice(at..at, std::iter::repeat_n(c, more));
    }
    let translate = !delete && b.is_some();
    if translate && second.is_empty() {
        say("tr", "the second string is empty");
        return Ok(1);
    }
    // with -c by bytes, as POSIX has it; by characters when one of the strings names one
    let whole = a.v.iter().chain(&second).any(|&c| (128..0x11_0000).contains(&c));
    // -c: those not named, in their order, go to the second string's in its order
    let order: Vec<u32> = if not && translate { (0..256u32).map(|c| if c > 127 { 0x11_0000 + c } else { c }).filter(|c| !first.contains_key(c)).collect() } else { Vec::new() };
    let last = second.last().copied().unwrap_or(0);
    let to = |c: u32| -> Option<u32> {
        // what c becomes; None: it is taken away
        let named = first.get(&c);
        if delete {
            return (named.is_some() == not).then_some(c);
        }
        if !translate {
            return Some(c);
        }
        let i = if not {
            if named.is_some() {
                return Some(c);
            }
            order.binary_search(&c).unwrap_or(usize::MAX)
        } else {
            match named {
                Some(&i) => i,
                None => return Some(c),
            }
        };
        if p.has('t') && i >= second.len() {
            return Some(c);
        }
        Some(second.get(i).copied().unwrap_or(last))
    };
    let squeezed: std::collections::HashSet<u32> = if want == 2 { second.iter().copied().collect() } else { a.v.iter().copied().collect() };
    let squeeze_not = want == 1 && not;
    let one = |c: u32| -> (Option<u32>, bool) {
        let t = to(c);
        (t, squeeze && t.is_some_and(|t| squeezed.contains(&t) != squeeze_not))
    };
    let table: Vec<(Option<u32>, bool)> = (0..256u32).map(|c| one(if c > 127 { 0x11_0000 + c } else { c })).collect();
    // byte for byte, when that is all it is
    let plain: Option<Vec<u8>> = if squeeze || whole { None } else { table.iter().map(|t| t.0.and_then(|c| if c < 128 { Some(c as u8) } else { c.checked_sub(0x11_0000).map(|c| c as u8) })).collect() };
    let mut from = stdin_raw();
    let mut out = Out::new("tr");
    let mut b = vec![0u8; 64 * 1024];
    let mut held: Vec<u8> = Vec::new();
    let mut before = None;
    loop {
        let n = match piece(&mut from, &mut b) {
            Ok(n) => n,
            Err(e) => {
                say_of("tr", b"stdin", &e);
                return Ok(out.done(1));
            }
        };
        if let Some(t) = &plain {
            b[..n].iter_mut().for_each(|c| *c = t[*c as usize]);
            out.put(&b[..n]);
            if n == 0 {
                break;
            }
            out.flush();
            continue;
        }
        held.extend_from_slice(&b[..n]);
        let mut o = Vec::with_capacity(held.len());
        let mut i = 0;
        while i < held.len() {
            let x = held[i];
            let (t, s) = if x < 128 || !whole {
                i += 1;
                table[x as usize]
            } else {
                // a character cut in two by the end of a piece waits for the rest
                if n > 0 && held.len() - i < 4 && next(&held[i..]).0 >= 0x11_0000 && x >= 0xC2 {
                    break;
                }
                let (c, l) = next(&held[i..]);
                i += l;
                one(c)
            };
            let Some(t) = t else { continue };
            if s && before == Some(t) {
                continue;
            }
            before = Some(t);
            write_char(t, &mut o);
        }
        held.drain(..i);
        out.put(&o);
        if n == 0 {
            break;
        }
        out.flush();
    }
    Ok(out.done(0))
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Order {
    /// n g h M V, or 0: by its bytes.
    kind: u8,
    reverse: bool,
    fold: bool,
    dictionary: bool,
    printable: bool,
    blanks: bool,
    end_blanks: bool,
}

impl Order {
    fn set(&mut self, c: u8, end: bool) -> bool {
        match c {
            b'n' | b'g' | b'h' | b'M' | b'V' => self.kind = c,
            b'r' => self.reverse = true,
            b'f' => self.fold = true,
            b'd' => self.dictionary = true,
            b'i' => self.printable = true,
            b'b' if end => self.end_blanks = true,
            b'b' => self.blanks = true,
            _ => return false,
        }
        true
    }
    fn plain(&self) -> bool {
        *self == Order::default()
    }
}

#[derive(Clone, Default)]
struct Key {
    field: usize,
    at: usize,
    end: Option<(usize, usize)>,
    order: Order,
}

fn key(s: &[u8]) -> Option<Key> {
    let mut i = 0;
    let num = |i: &mut usize| {
        let n = s[*i..].iter().take_while(|c| c.is_ascii_digit()).count();
        let v = std::str::from_utf8(&s[*i..*i + n]).ok()?.parse::<usize>().ok();
        *i += n;
        v
    };
    let mut k = Key { field: num(&mut i).filter(|&f| f > 0)?, at: 1, ..Key::default() };
    if s.get(i) == Some(&b'.') {
        i += 1;
        k.at = num(&mut i).filter(|&f| f > 0)?;
    }
    while i < s.len() && s[i] != b',' {
        if !k.order.set(s[i], false) {
            return None;
        }
        i += 1;
    }
    if s.get(i) == Some(&b',') {
        i += 1;
        let f = num(&mut i).filter(|&f| f > 0)?;
        let mut c = 0;
        if s.get(i) == Some(&b'.') {
            i += 1;
            c = num(&mut i)?;
        }
        k.end = Some((f, c));
        while i < s.len() {
            if !k.order.set(s[i], true) {
                return None;
            }
            i += 1;
        }
    }
    Some(k)
}

fn blank(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n')
}

/// Where field `n` begins and ends: between separators, or blanks and what follows them.
fn field(l: &[u8], n: usize, sep: Option<u8>) -> (usize, usize) {
    let mut at = 0;
    for k in 1.. {
        let end = match sep {
            Some(s) => l[at..].iter().position(|&c| c == s).map_or(l.len(), |i| at + i),
            None => {
                let b = l[at..].iter().take_while(|&&c| blank(c)).count();
                at + b + l[at + b..].iter().take_while(|&&c| !blank(c)).count()
            }
        };
        if k == n {
            return (at, end);
        }
        if end >= l.len() {
            break;
        }
        at = end + usize::from(sep.is_some());
    }
    (l.len(), l.len())
}

impl Key {
    fn of<'a>(&self, l: &'a [u8], sep: Option<u8>) -> &'a [u8] {
        let skip = |at: usize, end: usize| at + l[at..end].iter().take_while(|&&c| blank(c)).count();
        let (a, e) = field(l, self.field, sep);
        let a = if self.order.blanks || (self.order.kind != 0 && self.at == 1) { skip(a, e) } else { a };
        let from = (a + self.at - 1).min(l.len());
        let to = match self.end {
            None => l.len(),
            Some((f, 0)) => field(l, f, sep).1,
            Some((f, c)) => {
                let (a, e) = field(l, f, sep);
                (if self.order.end_blanks { skip(a, e) } else { a } + c).min(l.len())
            }
        };
        &l[from..to.max(from)]
    }
}

/// `-n`: digits and a point, as long as they are: no number is rounded.
fn by_number(a: &[u8], b: &[u8]) -> Ordering {
    fn parts(s: &[u8]) -> (bool, &[u8], &[u8]) {
        let s = &s[s.iter().take_while(|&&c| blank(c)).count()..];
        let (minus, s) = match s.strip_prefix(b"-") {
            Some(r) => (true, r),
            None => (false, s),
        };
        let n = s.iter().take_while(|c| c.is_ascii_digit()).count();
        let z = s[..n].iter().take_while(|&&c| c == b'0').count();
        let f = match s.get(n) {
            Some(b'.') => {
                let f = &s[n + 1..];
                let f = &f[..f.iter().take_while(|c| c.is_ascii_digit()).count()];
                &f[..f.iter().rposition(|&c| c != b'0').map_or(0, |i| i + 1)]
            }
            _ => &[],
        };
        let zero = z == n && f.is_empty();
        (minus && !zero, &s[z..n], f)
    }
    let ((ma, a, fa), (mb, b, fb)) = (parts(a), parts(b));
    if ma != mb {
        return mb.cmp(&ma);
    }
    let o = a.len().cmp(&b.len()).then_with(|| a.cmp(b)).then_with(|| fa.cmp(fb));
    if ma {
        o.reverse()
    } else {
        o
    }
}

fn general(s: &[u8]) -> f64 {
    let s = &s[s.iter().take_while(|&&c| blank(c)).count()..];
    let n = float_long(s);
    std::str::from_utf8(&s[..n]).ok().and_then(|t| t.parse().ok()).unwrap_or(f64::NEG_INFINITY)
}

fn compare(a: &[u8], b: &[u8], o: &Order) -> Ordering {
    let r = match o.kind {
        b'n' => by_number(a, b),
        b'g' => general(a).total_cmp(&general(b)),
        b'h' => {
            let unit = |s: &[u8]| {
                let s = &s[s.iter().take_while(|&&c| blank(c)).count()..];
                let n = s.iter().take_while(|&&c| c.is_ascii_digit() || c == b'.' || c == b'-').count();
                let u = s.get(n).and_then(|c| b"KMGTPEZY".iter().position(|x| *x == c.to_ascii_uppercase())).map_or(0, |i| i as i32 + 1);
                let v = s[..n].iter().any(|c| (b'1'..=b'9').contains(c));
                match (v, s.first()) {
                    (false, _) => 0,
                    (_, Some(b'-')) => -u - 1,
                    _ => u + 1,
                }
            };
            unit(a).cmp(&unit(b)).then_with(|| by_number(a, b))
        }
        b'M' => {
            let m = |s: &[u8]| {
                let s = &s[s.iter().take_while(|&&c| blank(c)).count()..];
                let t: Vec<u8> = s.iter().take(3).map(u8::to_ascii_lowercase).collect();
                crate::time::MONTHS.iter().position(|m| m.as_bytes()[..3].to_ascii_lowercase() == t).map_or(0, |i| i + 1)
            };
            m(a).cmp(&m(b))
        }
        b'V' => by_version(a, b),
        _ if o.dictionary || o.printable || o.fold => {
            let f = |s: &[u8]| -> Vec<u8> {
                let s = String::from_utf8_lossy(s);
                let keep = |c: &char| !(o.dictionary && !(Kind::Alnum.has(*c as u32) || *c == ' ' || *c == '\t') || o.printable && c.is_control());
                let s: String = s.chars().filter(keep).collect();
                if o.fold { s.to_uppercase() } else { s }.into_bytes()
            };
            f(a).cmp(&f(b))
        }
        _ => a.cmp(b),
    };
    if o.reverse {
        r.reverse()
    } else {
        r
    }
}

pub fn sort(args: &[OsString]) -> Result<i32, i32> {
    let long = &[
        ("numeric-sort", 'n'),
        ("general-numeric-sort", 'g'),
        ("human-numeric-sort", 'h'),
        ("month-sort", 'M'),
        ("version-sort", 'V'),
        ("reverse", 'r'),
        ("unique", 'u'),
        ("check", 'c'),
        ("stable", 's'),
        ("zero-terminated", 'z'),
        ("ignore-leading-blanks", 'b'),
        ("dictionary-order", 'd'),
        ("ignore-case", 'f'),
        ("ignore-nonprinting", 'i'),
        ("merge", 'm'),
        ("output=", 'o'),
        ("key=", 'k'),
        ("field-separator=", 't'),
        ("temporary-directory=", 'T'),
        ("buffer-size=", 'S'),
    ];
    let p = options("sort", args, &Spec { short: "nghMVrucCszbdfimo:k:t:T:S:", long, first: false })?;
    let mut all = Order::default();
    p.opts.iter().for_each(|(c, _)| {
        if c.is_ascii() {
            all.set(*c as u8, false);
        }
    });
    let sep = match p.value('t') {
        None => None,
        Some([c]) => Some(*c),
        Some(b"\\0") => Some(0),
        Some(s) => {
            say("sort", &format!("the separator is one byte, not '{}'", shown(s)));
            return Ok(2);
        }
    };
    let mut keys = Vec::new();
    for (_, k) in p.opts.iter().filter(|o| o.0 == 'k') {
        let Some(mut k) = key(k) else {
            say("sort", &format!("not a key: '{}'", shown(k)));
            return Ok(2);
        };
        // a key that says nothing of its order takes the one given for all
        if k.order.plain() {
            k.order = Order { end_blanks: all.blanks, ..all };
        }
        keys.push(k);
    }
    let end = if p.has('z') { 0 } else { b'\n' };
    let mut text = Vec::new();
    for f in given(&p) {
        let r = open(&f).and_then(|mut h| h.read_to_end(&mut text));
        if let Err(e) = r {
            say_of("sort", bytes(&f), &e);
            return Ok(2);
        }
        if text.last().is_some_and(|&c| c != end) {
            text.push(end);
        }
    }
    let mut lines: Vec<&[u8]> = text.split(|&b| b == end).collect();
    lines.pop();
    let by_keys = |a: &[u8], b: &[u8]| {
        if keys.is_empty() {
            let from = |l: &[u8]| if all.blanks { l.iter().take_while(|&&c| blank(c)).count() } else { 0 };
            return compare(&a[from(a)..], &b[from(b)..], &all);
        }
        keys.iter().map(|k| compare(k.of(a, sep), k.of(b, sep), &k.order)).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
    };
    let (unique, stable) = (p.has('u'), p.has('s'));
    // lines alike by their keys: by all of their bytes
    let last = |a: &[u8], b: &[u8]| {
        if unique || stable {
            return Ordering::Equal;
        }
        if all.reverse {
            b.cmp(a)
        } else {
            a.cmp(b)
        }
    };
    let order = |a: &&[u8], b: &&[u8]| by_keys(a, b).then_with(|| last(a, b));
    if p.last_of("cC").is_some() {
        for (i, w) in lines.windows(2).enumerate() {
            let o = order(&w[0], &w[1]);
            if o.is_gt() || unique && o.is_eq() {
                if p.last_of("cC") == Some('c') {
                    say("sort", &format!("line {} is out of order: {}", i + 2, shown(w[1])));
                }
                return Ok(1);
            }
        }
        return Ok(0);
    }
    lines.sort_by(order);
    if unique {
        lines.dedup_by(|b, a| by_keys(a, b).is_eq());
    }
    // the output may be one of the inputs: all is read by now
    let mut out = match p.value('o') {
        None => Out::new("sort"),
        Some(o) => {
            use phai_sys::at::{Dir, O_CREAT, O_TRUNC, O_WRONLY};
            match Dir::HERE.open(&os(o), O_WRONLY | O_CREAT | O_TRUNC, 0o666) {
                Ok(f) => Out::to_file("sort", f),
                Err(e) => {
                    say_of("sort", o, &e);
                    return Ok(2);
                }
            }
        }
    };
    for l in lines {
        out.put(l);
        out.put(&[end]);
    }
    Ok(out.done(0))
}

pub fn uniq(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("count", 'c'), ("repeated", 'd'), ("unique", 'u'), ("ignore-case", 'i'), ("zero-terminated", 'z'), ("skip-fields=", 'f'), ("skip-chars=", 's'), ("check-chars=", 'w')];
    let p = options("uniq", args, &Spec { short: "cduizf:s:w:", long, first: false })?;
    if p.rest.len() > 2 {
        return Err(usage("uniq", "one file to read and one to write", "อ่านได้หนึ่งไฟล์ เขียนได้หนึ่งไฟล์"));
    }
    let num = |c: char, or: usize| match p.value(c) {
        None => Ok(or),
        Some(v) => std::str::from_utf8(v).ok().and_then(|v| v.parse().ok()).ok_or_else(|| {
            say("uniq", &format!("not a number: '{}'", shown(v)));
            1
        }),
    };
    let (fields, skip, wide) = (num('f', 0)?, num('s', 0)?, num('w', usize::MAX)?);
    let end = if p.has('z') { 0 } else { b'\n' };
    let name = p.rest.first().cloned().unwrap_or_else(|| "-".into());
    let h = open(&name).map_err(|e| {
        say_of("uniq", bytes(&name), &e);
        1
    })?;
    let mut out = match p.rest.get(1).filter(|o| *o != "-") {
        None => Out::new("uniq"),
        Some(o) => {
            use phai_sys::at::{Dir, O_CREAT, O_TRUNC, O_WRONLY};
            Out::to_file(
                "uniq",
                Dir::HERE.open(o, O_WRONLY | O_CREAT | O_TRUNC, 0o666).map_err(|e| {
                    say_of("uniq", bytes(o), &e);
                    1
                })?,
            )
        }
    };
    let part = |l: &[u8]| -> Vec<u8> {
        let mut at = 0;
        for _ in 0..fields {
            at += l[at..].iter().take_while(|&&c| blank(c)).count();
            at += l[at..].iter().take_while(|&&c| !blank(c)).count();
        }
        for _ in 0..skip {
            if at >= l.len() {
                break;
            }
            at += next(&l[at..]).1;
        }
        let l = &l[at..];
        let mut to = 0;
        let mut n = 0;
        while to < l.len() && n < wide {
            to += next(&l[to..]).1;
            n += 1;
        }
        let l = &l[..to];
        if p.has('i') {
            String::from_utf8_lossy(l).to_lowercase().into_bytes()
        } else {
            l.to_vec()
        }
    };
    let mut from = Lines::new(h, end);
    let (mut line, mut first, mut key, mut count) = (Vec::new(), Vec::new(), Vec::new(), 0u64);
    let mut say_one = |l: &[u8], n: u64| {
        if n == 0 || (p.has('d') && n < 2) || (p.has('u') && n > 1) {
            return;
        }
        if p.has('c') {
            out.put(format!("{n:>7} ").as_bytes());
        }
        out.put(l);
        out.put(&[end]);
    };
    loop {
        match from.next(&mut line) {
            Ok(false) => break,
            Ok(true) => {}
            Err(e) => {
                say_of("uniq", bytes(&name), &e);
                say_one(&first, count);
                return Ok(out.done(1));
            }
        }
        let k = part(&line);
        if count > 0 && k == key {
            count += 1;
            continue;
        }
        say_one(&first, count);
        std::mem::swap(&mut first, &mut line);
        key = k;
        count = 1;
    }
    say_one(&first, count);
    Ok(out.done(0))
}

pub fn paste(args: &[OsString]) -> Result<i32, i32> {
    let p = options("paste", args, &Spec { short: "sd:z", long: &[("serial", 's'), ("delimiters=", 'd'), ("zero-terminated", 'z')], first: false })?;
    let mut seps: Vec<Vec<u8>> = Vec::new();
    let d = p.value('d').unwrap_or(b"\t");
    let mut i = 0;
    while i < d.len() {
        if d[i] == b'\\' && i + 1 < d.len() {
            seps.push(match d[i + 1] {
                b'n' => b"\n".to_vec(),
                b't' => b"\t".to_vec(),
                b'0' => Vec::new(),
                c => vec![c],
            });
            i += 2;
        } else {
            let n = next(&d[i..]).1;
            seps.push(d[i..i + n].to_vec());
            i += n;
        }
    }
    if seps.is_empty() {
        seps.push(Vec::new());
    }
    let end = if p.has('z') { 0 } else { b'\n' };
    let mut out = Out::new("paste");
    let mut code = 0;
    let mut files: Vec<Option<Lines>> = Vec::new();
    // which of them each column reads: `-` twice takes one line after another of the same input
    let mut columns = Vec::new();
    let mut input = None;
    for f in given(&p) {
        if f == "-" {
            if let Some(i) = input {
                columns.push(i);
                continue;
            }
            input = Some(files.len());
        }
        match open(&f) {
            Ok(h) => {
                columns.push(files.len());
                files.push(Some(Lines::new(h, end)));
            }
            Err(e) => {
                say_of("paste", bytes(&f), &e);
                code = 1;
                if !p.has('s') {
                    return Ok(1);
                }
            }
        }
    }
    let mut line = Vec::new();
    if p.has('s') {
        for f in files.iter_mut().flatten() {
            let mut k = 0;
            while f.next(&mut line).unwrap_or(false) {
                if k > 0 {
                    out.put(&seps[(k - 1) % seps.len()]);
                }
                out.put(&line);
                k += 1;
            }
            out.put(&[end]);
        }
        return Ok(out.done(code));
    }
    loop {
        let mut row = Vec::new();
        let mut any = false;
        let n = columns.len();
        for (i, &c) in columns.iter().enumerate() {
            if let Some(h) = &mut files[c] {
                if h.next(&mut line).unwrap_or(false) {
                    any = true;
                    row.extend_from_slice(&line);
                } else {
                    files[c] = None;
                }
            }
            if i + 1 < n {
                row.extend_from_slice(&seps[i % seps.len()]);
            }
        }
        if !any {
            break;
        }
        out.put(&row);
        out.put(&[end]);
    }
    Ok(out.done(code))
}

pub fn comm(args: &[OsString]) -> Result<i32, i32> {
    let p = options("comm", args, &Spec { short: "123", long: &[], first: false })?;
    let [a, b] = &p.rest[..] else { return Err(missing("comm")) };
    let get = |f: &OsString| {
        open(f).map(|h| Lines::new(h, b'\n')).map_err(|e| {
            say_of("comm", bytes(f), &e);
            1
        })
    };
    let (mut fa, mut fb) = (get(a)?, get(b)?);
    let (mut la, mut lb) = (Vec::new(), Vec::new());
    let (mut ma, mut mb) = (fa.next(&mut la).unwrap_or(false), fb.next(&mut lb).unwrap_or(false));
    let mut out = Out::new("comm");
    let mut row = |n: usize, l: &[u8]| {
        let shown = |c: usize| !p.has(['1', '2', '3'][c]);
        if shown(n) {
            (0..n).filter(|&c| shown(c)).for_each(|_| out.put(b"\t"));
            out.line(l);
        }
    };
    while ma || mb {
        let o = match (ma, mb) {
            (true, false) => Ordering::Less,
            (false, _) => Ordering::Greater,
            _ => la.cmp(&lb),
        };
        match o {
            Ordering::Less => row(0, &la),
            Ordering::Greater => row(1, &lb),
            Ordering::Equal => row(2, &la),
        }
        if o.is_le() {
            ma = fa.next(&mut la).unwrap_or(false);
        }
        if o.is_ge() {
            mb = fb.next(&mut lb).unwrap_or(false);
        }
    }
    Ok(out.done(0))
}

pub fn tac(args: &[OsString]) -> Result<i32, i32> {
    let p = options("tac", args, &Spec { short: "", long: &[], first: false })?;
    let mut out = Out::new("tac");
    let mut code = 0;
    for f in given(&p) {
        let mut text = Vec::new();
        if let Err(e) = open(&f).and_then(|mut h| h.read_to_end(&mut text)) {
            say_of("tac", bytes(&f), &e);
            code = 1;
            continue;
        }
        for l in text.split_inclusive(|&b| b == b'\n').rev() {
            out.put(l);
        }
    }
    Ok(out.done(code))
}

pub fn nl(args: &[OsString]) -> Result<i32, i32> {
    let p = options("nl", args, &Spec { short: "b:i:s:v:w:", long: &[("body-numbering=", 'b'), ("line-increment=", 'i'), ("number-separator=", 's'), ("starting-line-number=", 'v'), ("number-width=", 'w')], first: false })?;
    let num = |c: char, or: i64| match p.value(c) {
        None => Ok(or),
        Some(v) => std::str::from_utf8(v).ok().and_then(|v| v.parse().ok()).ok_or_else(|| {
            say("nl", &format!("not a number: '{}'", shown(v)));
            1
        }),
    };
    let (mut n, by, wide) = (num('v', 1)?, num('i', 1)?, num('w', 6)?.clamp(1, 1000) as usize);
    let which = match p.value('b') {
        None | Some(b"t") => b't',
        Some(b"a") => b'a',
        Some(b"n") => b'n',
        Some(v) => {
            say("nl", &format!("not a style: '{}' (a, t or n)", shown(v)));
            return Ok(1);
        }
    };
    let sep = p.value('s').unwrap_or(b"\t").to_vec();
    let mut out = Out::new("nl");
    let mut code = 0;
    let mut line = Vec::new();
    for f in given(&p) {
        let r = open(&f).and_then(|h| {
            let mut from = Lines::new(h, b'\n');
            while from.next(&mut line)? {
                if which == b'a' || which == b't' && !line.is_empty() {
                    out.put(format!("{n:>wide$}").as_bytes());
                    out.put(&sep);
                    n = n.saturating_add(by);
                } else {
                    out.put(&vec![b' '; wide + sep.len()]);
                }
                out.line(&line);
            }
            Ok(())
        });
        if let Err(e) = r {
            say_of("nl", bytes(&f), &e);
            code = 1;
        }
    }
    Ok(out.done(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_any_length() {
        let mut v = ["10", "9", "-1", "-10", "0.5", ".25", "00012", "", "x", "99999999999999999999999", "99999999999999999999998", "-0"];
        v.sort_by(|a, b| by_number(a.as_bytes(), b.as_bytes()));
        assert_eq!(v, ["-10", "-1", "", "x", "-0", ".25", "0.5", "9", "10", "00012", "99999999999999999999998", "99999999999999999999999"]);
    }

    #[test]
    fn keys() {
        let k = |s: &str, l: &str, sep: Option<u8>| String::from_utf8(key(s.as_bytes()).unwrap().of(l.as_bytes(), sep).to_vec()).unwrap();
        assert_eq!(k("2", "a b c", None), " b c");
        assert_eq!(k("2,2", "a  b c", None), "  b");
        assert_eq!(k("2b,2", "a  b c", None), "b");
        assert_eq!(k("2.2,2.3", "a:bcde:f", Some(b':')), "cd");
        assert_eq!(k("3,3", "a:b", Some(b':')), "");
        assert_eq!(k("1,1", ":b", Some(b':')), "");
        for bad in ["", "0", "1x", "1,", "1.0", "a"] {
            assert!(key(bad.as_bytes()).is_none(), "{bad}");
        }
    }

    #[test]
    fn lists() {
        assert_eq!(list(b"3-5,1,4-7,9-"), Some(vec![(1, 1), (3, 7), (9, usize::MAX)]));
        assert_eq!(list(b"-2"), Some(vec![(1, 2)]));
        for bad in [&b"0"[..], b"", b"-", b"3-1", b"a", b"1,,2"] {
            assert_eq!(list(bad), None);
        }
    }

    #[test]
    fn strings_of_tr() {
        let c = |s: &str| chars(s.as_bytes()).unwrap().v.iter().map(|&c| char::from_u32(c).unwrap()).collect::<String>();
        assert_eq!(c("a-e"), "abcde");
        assert_eq!(c("a\\-e"), "a-e");
        assert_eq!(c("[:digit:]x"), "0123456789x");
        assert_eq!(c("\\n\\101[b*3]"), "\nAbbb");
        assert_eq!(c("[=a=]-"), "a-");
        assert_eq!(c("[abc]"), "[abc]");
        assert_eq!(c("ก-ค"), "กขฃค");
        assert!(chars(b"z-a").is_err() && chars(b"[:nope:]").is_err());
    }
}
