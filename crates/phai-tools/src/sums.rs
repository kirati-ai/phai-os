//! Bytes added up, compared and written out: `md5sum`, `sha1sum`, `sha256sum`, `sha512sum`, `cksum`, `cmp`, `base64`, `od`.

use super::read::{open, piece};
use super::say::Spec as Form;
use crate::util::*;
use phai_crypto::md::{Md5, Sha1};
use phai_crypto::sha512::Sha512;
use phai_crypto::Sha256;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Seek, SeekFrom};

enum Sum {
    Md5(Md5),
    Sha1(Sha1),
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Sum {
    fn new(cmd: &str) -> Sum {
        match cmd {
            "md5sum" => Sum::Md5(Md5::default()),
            "sha1sum" => Sum::Sha1(Sha1::default()),
            "sha256sum" => Sum::Sha256(Sha256::new()),
            _ => Sum::Sha512(Sha512::new()),
        }
    }

    fn add(&mut self, b: &[u8]) {
        match self {
            Sum::Md5(s) => s.update(b),
            Sum::Sha1(s) => s.update(b),
            Sum::Sha256(s) => s.update(b),
            Sum::Sha512(s) => s.update(b),
        }
    }

    fn done(self) -> String {
        match self {
            Sum::Md5(s) => phai_crypto::hex(&s.finish()),
            Sum::Sha1(s) => phai_crypto::hex(&s.finish()),
            Sum::Sha256(s) => phai_crypto::hex(&s.finish()),
            Sum::Sha512(s) => phai_crypto::hex(&s.finish()),
        }
    }
}

fn each(f: &mut impl Read, mut to: impl FnMut(&[u8])) -> io::Result<()> {
    let mut b = vec![0u8; 256 * 1024];
    loop {
        match piece(f, &mut b)? {
            0 => return Ok(()),
            n => to(&b[..n]),
        }
    }
}

fn of(cmd: &str, name: &OsStr) -> io::Result<String> {
    let mut s = Sum::new(cmd);
    each(&mut open(name)?, |b| s.add(b))?;
    Ok(s.done())
}

pub fn md5sum(args: &[OsString]) -> Result<i32, i32> {
    sum("md5sum", 32, args)
}
pub fn sha1sum(args: &[OsString]) -> Result<i32, i32> {
    sum("sha1sum", 40, args)
}
pub fn sha256sum(args: &[OsString]) -> Result<i32, i32> {
    sum("sha256sum", 64, args)
}
pub fn sha512sum(args: &[OsString]) -> Result<i32, i32> {
    sum("sha512sum", 128, args)
}

/// A line of a list: the sum and the name; a name with a line end in it is written `\n`, and the line begins with `\`.
fn listed(l: &[u8], len: usize) -> Option<(Vec<u8>, Vec<u8>)> {
    let (odd, l) = l.strip_prefix(b"\\").map_or((false, l), |l| (true, l));
    let (h, r) = (l.get(..len)?, l.get(len..)?);
    let name = r.strip_prefix(b"  ").or_else(|| r.strip_prefix(b" *")).filter(|n| !n.is_empty())?;
    if !h.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut n = Vec::new();
    let mut it = name.iter().copied();
    while let Some(c) = it.next() {
        n.push(if odd && c == b'\\' {
            match it.next()? {
                b'n' => b'\n',
                b'\\' => b'\\',
                _ => return None,
            }
        } else {
            c
        });
    }
    Some((h.to_ascii_lowercase(), n))
}

fn sum(cmd: &'static str, len: usize, args: &[OsString]) -> Result<i32, i32> {
    let long = &[("check", 'c'), ("status", 's'), ("warn", 'w'), ("binary", 'b'), ("text", 't'), ("quiet", 'q')];
    let p = options(cmd, args, &Spec { short: "cswbtq", long, first: false })?;
    if !p.has('c') && (p.has('s') || p.has('w') || p.has('q')) {
        return Err(usage(cmd, "-s, -w and --quiet go with -c", "-s -w และ --quiet ใช้คู่กับ -c"));
    }
    let here = [OsString::from("-")];
    let names = if p.rest.is_empty() { &here[..] } else { &p.rest };
    let mut out = Out::new(cmd);
    let mut code = 0;
    for f in names {
        if !p.has('c') {
            match of(cmd, f) {
                Ok(h) => {
                    let n = bytes(f);
                    let odd = n.contains(&b'\n');
                    let mut l = if odd { b"\\".to_vec() } else { Vec::new() };
                    l.extend_from_slice(h.as_bytes());
                    l.extend_from_slice(b"  ");
                    for c in n {
                        match c {
                            b'\n' => l.extend_from_slice(b"\\n"),
                            b'\\' if odd => l.extend_from_slice(b"\\\\"),
                            c => l.push(*c),
                        }
                    }
                    out.line(&l);
                }
                Err(e) => {
                    out.flush();
                    say_of(cmd, bytes(f), &e);
                    code = 1;
                }
            }
            continue;
        }
        let mut list = Vec::new();
        if let Err(e) = open(f).and_then(|mut h| h.read_to_end(&mut list)) {
            say_of(cmd, bytes(f), &e);
            code = 1;
            continue;
        }
        let (mut good, mut bad, mut gone, mut odd) = (0u64, 0u64, 0u64, 0u64);
        for (i, l) in list.split(|c| *c == b'\n').enumerate() {
            let l = l.strip_suffix(b"\r").unwrap_or(l);
            if l.is_empty() || l.starts_with(b"#") {
                continue;
            }
            let Some((want, name)) = listed(l, len) else {
                odd += 1;
                if p.has('w') {
                    out.flush();
                    say(cmd, &format!("{}: line {} is not a sum and a name", shown(bytes(f)), i + 1));
                }
                continue;
            };
            let word = match of(cmd, &os(&name)) {
                Ok(h) if h.as_bytes() == want => {
                    good += 1;
                    "OK"
                }
                Ok(_) => {
                    bad += 1;
                    "FAILED"
                }
                Err(e) => {
                    gone += 1;
                    out.flush();
                    if !p.has('s') {
                        say_of(cmd, &name, &e);
                    }
                    "FAILED"
                }
            };
            if !p.has('s') && !(p.has('q') && word == "OK") {
                out.line(&[&name[..], b": ", word.as_bytes()].concat());
            }
        }
        out.flush();
        let all = good + bad + gone;
        if !p.has('s') {
            if all == 0 {
                say(cmd, &format!("{}: no sum of this kind in it", shown(bytes(f))));
            } else if odd > 0 {
                say(cmd, &format!("WARNING: {odd} lines are not a sum and a name"));
            }
            if gone > 0 {
                say(cmd, &format!("WARNING: {gone} of {all} files could not be read"));
            }
            if bad > 0 {
                say(cmd, &format!("WARNING: {bad} of {all} computed sums did NOT match"));
            }
        }
        if all == 0 || bad + gone > 0 {
            code = 1;
        }
    }
    Ok(out.done(code))
}

/// The CRC POSIX's cksum has: 0x04C11DB7, the highest bit first, the length at the end.
fn crc_table() -> [u32; 256] {
    std::array::from_fn(|i| (0..8).fold((i as u32) << 24, |c, _| if c & 1 << 31 != 0 { c << 1 ^ 0x04C1_1DB7 } else { c << 1 }))
}

pub fn cksum(args: &[OsString]) -> Result<i32, i32> {
    let p = options("cksum", args, &Spec { short: "", long: &[], first: false })?;
    let t = crc_table();
    let mut out = Out::new("cksum");
    let mut code = 0;
    let mut one = |f: &OsStr, name: &[u8]| {
        let (mut c, mut n) = (0u32, 0u64);
        let step = |c: u32, b: u8| c << 8 ^ t[usize::from((c >> 24) as u8 ^ b)];
        let r = open(f).and_then(|mut h| {
            each(&mut h, |b| {
                n += b.len() as u64;
                c = b.iter().fold(c, |c, b| step(c, *b));
            })
        });
        if let Err(e) = r {
            out.flush();
            say_of("cksum", bytes(f), &e);
            code = 1;
            return;
        }
        let mut l = n;
        while l != 0 {
            c = step(c, l as u8);
            l >>= 8;
        }
        out.line(&[format!("{} {n}", !c).as_bytes(), name].concat());
    };
    if p.rest.is_empty() {
        one(OsStr::new("-"), b"");
    }
    for f in &p.rest {
        one(f, &[b" ", bytes(f)].concat());
    }
    Ok(out.done(code))
}

pub fn cmp(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("verbose", 'l'), ("quiet", 's'), ("silent", 's'), ("bytes=", 'n')];
    let p = options("cmp", args, &Spec { short: "lsn:", long, first: false })?;
    if p.has('l') && p.has('s') {
        return Err(usage("cmp", "-l and -s do not go together", "-l กับ -s ใช้พร้อมกันไม่ได้"));
    }
    if p.rest.is_empty() {
        return Err(missing("cmp"));
    }
    if p.rest.len() > 4 {
        return Err(usage("cmp", "two files, and how much of each to pass over", "สองไฟล์ กับจำนวนที่ข้ามของแต่ละไฟล์"));
    }
    let number = |v: &[u8]| {
        size(v).ok_or_else(|| {
            say("cmp", &format!("not a number: '{}'", shown(v)));
            2
        })
    };
    let mut left = p.value('n').map(number).transpose()?.unwrap_or(u64::MAX);
    let dash = OsString::from("-");
    let names = [&p.rest[0], p.rest.get(1).unwrap_or(&dash)];
    let mut skip = [0u64; 2];
    for (s, a) in skip.iter_mut().zip(p.rest.iter().skip(2)) {
        *s = number(bytes(a))?;
    }
    let fail = |i: usize, e: &io::Error| {
        // -s says nothing of a difference; of a file that cannot be read POSIX lets it speak
        if !p.has('s') {
            say_of("cmp", bytes(names[i]), e);
        }
        2
    };
    let mut f = Vec::new();
    for i in 0..2 {
        let mut h = open(names[i]).map_err(|e| fail(i, &e))?;
        if skip[i] > 0 && h.seek(SeekFrom::Current(skip[i] as i64)).is_err() {
            io::copy(&mut (&mut h).take(skip[i]), &mut io::sink()).map_err(|e| fail(i, &e))?;
        }
        f.push(h);
    }
    // a file against itself, from the same place
    let mut b = [vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]];
    let mut out = Out::new("cmp");
    let (mut at, mut line, mut code) = (0u64, 1u64, 0);
    let mut have = [0usize; 2];
    let mut end = [false; 2];
    loop {
        for i in 0..2 {
            while have[i] < b[i].len() && !end[i] {
                let from = have[i];
                match piece(&mut f[i], &mut b[i][from..]).map_err(|e| fail(i, &e))? {
                    0 => end[i] = true,
                    n => have[i] += n,
                }
            }
        }
        let n = (have[0].min(have[1]) as u64).min(left) as usize;
        let (x, y) = (&b[0][..n], &b[1][..n]);
        if x != y {
            if p.has('s') {
                return Ok(1);
            }
            for (i, (x, y)) in x.iter().zip(y).enumerate() {
                if x != y {
                    code = 1;
                    if !p.has('l') {
                        out.line(&[bytes(names[0]), b" ", bytes(names[1]), format!(" differ: char {}, line {line}", at + i as u64 + 1).as_bytes()].concat());
                        return Ok(out.done(1));
                    }
                    out.line(format!("{} {x:o} {y:o}", at + i as u64 + 1).as_bytes());
                }
                line += u64::from(*x == b'\n');
            }
        } else if !p.has('s') && !p.has('l') {
            line += x.iter().filter(|c| **c == b'\n').count() as u64;
        }
        at += n as u64;
        left -= n as u64;
        if left == 0 {
            break;
        }
        for i in 0..2 {
            b[i].copy_within(n..have[i], 0);
            have[i] -= n;
        }
        let over = [end[0] && have[0] == 0, end[1] && have[1] == 0];
        if over == [true, true] {
            break;
        }
        if over[0] || over[1] {
            out.flush();
            if !p.has('s') {
                say("cmp", &format!("EOF on {}", shown(bytes(names[usize::from(over[1])]))));
            }
            code = 1;
            break;
        }
    }
    Ok(out.done(code))
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// base64 (RFC 4648 section 4) read as it comes: line ends passed over. Err: a letter that is none of it, or cut short.
#[derive(Default)]
struct Read64 {
    held: u32,
    n: u32,
    pads: u32,
}

impl Read64 {
    fn add(&mut self, b: &[u8], to: &mut Vec<u8>) -> Result<(), ()> {
        for c in b {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'\n' | b'\r' => continue,
                b'=' => {
                    self.pads += 1;
                    if self.n + self.pads == 4 && self.n >= 2 {
                        self.end(to)?;
                    } else if self.n < 2 || self.n + self.pads > 4 {
                        return Err(());
                    }
                    continue;
                }
                _ => return Err(()),
            };
            // whole ones may follow one another, a = between them
            if self.pads > 0 {
                return Err(());
            }
            self.held = self.held << 6 | u32::from(v);
            self.n += 1;
            if self.n == 4 {
                to.extend_from_slice(&self.held.to_be_bytes()[1..]);
                (self.held, self.n) = (0, 0);
            }
        }
        Ok(())
    }

    fn end(&mut self, to: &mut Vec<u8>) -> Result<(), ()> {
        match self.n {
            0 => {}
            2 => to.push((self.held >> 4) as u8),
            3 => to.extend_from_slice(&((self.held >> 2) as u16).to_be_bytes()),
            _ => return Err(()),
        }
        *self = Read64::default();
        Ok(())
    }
}

pub fn base64(args: &[OsString]) -> Result<i32, i32> {
    let p = options("base64", args, &Spec { short: "dw:", long: &[("decode", 'd'), ("wrap=", 'w')], first: false })?;
    if p.rest.len() > 1 {
        return Err(usage("base64", "one file only", "บอกไฟล์ได้อันเดียว"));
    }
    let wrap = match p.value('w') {
        None => 76,
        Some(v) => std::str::from_utf8(v).ok().and_then(|v| v.parse::<usize>().ok()).ok_or_else(|| {
            say("base64", &format!("not a width: '{}'", shown(v)));
            1
        })?,
    };
    let name = p.rest.first().cloned().unwrap_or_else(|| "-".into());
    let fail = |e: &io::Error| {
        say_of("base64", bytes(&name), e);
        1
    };
    let mut f = open(&name).map_err(|e| fail(&e))?;
    let mut out = Out::new("base64");
    if p.has('d') {
        let mut r = Read64::default();
        let mut v = Vec::new();
        let mut good = true;
        each(&mut f, |b| {
            if good {
                good = r.add(b, &mut v).is_ok();
                out.put(&v);
                v.clear();
            }
        })
        .map_err(|e| fail(&e))?;
        if !good || r.n != 0 || r.pads != 0 {
            out.flush();
            say("base64", &format!("{}: not base64, or cut short", shown(bytes(&name))));
            return Ok(1);
        }
        return Ok(out.done(0));
    }
    let mut held: Vec<u8> = Vec::new();
    let mut col = 0;
    let mut put = |t: &[u8], out: &mut Out| {
        let mut t = t;
        while !t.is_empty() {
            let n = if wrap == 0 { t.len() } else { t.len().min(wrap - col) };
            out.put(&t[..n]);
            col += n;
            t = &t[n..];
            if wrap > 0 && col == wrap {
                out.put(b"\n");
                col = 0;
            }
        }
        col
    };
    let four = |c: &[u8]| {
        let v = c.iter().fold(0u32, |v, b| v << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        let mut t = [18, 12, 6, 0].map(|s| LETTERS[(v >> s & 63) as usize]);
        t[c.len() + 1..].fill(b'=');
        t
    };
    each(&mut f, |b| {
        held.extend_from_slice(b);
        let n = held.len() / 3 * 3;
        let t: Vec<u8> = held[..n].chunks_exact(3).flat_map(four).collect();
        put(&t, &mut out);
        held.drain(..n);
    })
    .map_err(|e| fail(&e))?;
    let last = if held.is_empty() { put(b"", &mut out) } else { put(&four(&held), &mut out) };
    if wrap > 0 && last > 0 {
        out.put(b"\n");
    }
    Ok(out.done(0))
}

/// One way `od` writes a line: the kind, so many bytes each, so many columns each (the space before them not counted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kind {
    c: u8,
    size: usize,
    wide: usize,
}

fn kinds(s: &[u8]) -> Option<Vec<Kind>> {
    let mut v = Vec::new();
    let mut i = 0;
    while let Some(&c) = s.get(i) {
        i += 1;
        let n = s[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        let mut size = match (n, s.get(i)) {
            (0, Some(b'C')) if c != b'f' => Some(1),
            (0, Some(b'S')) if c != b'f' => Some(2),
            (0, Some(b'I')) if c != b'f' => Some(4),
            (0, Some(b'L')) => Some(8),
            (0, Some(b'F')) if c == b'f' => Some(4),
            (0, Some(b'D')) if c == b'f' => Some(8),
            (0, _) => None,
            _ => {
                i += n;
                Some(std::str::from_utf8(&s[i - n..i]).ok()?.parse().ok()?)
            }
        };
        if n == 0 && size.is_some() {
            i += 1;
        }
        let wide = match c {
            b'a' | b'c' => {
                if size.is_some() {
                    return None;
                }
                size = Some(1);
                3
            }
            b'f' => match size.unwrap_or(8) {
                4 => 15,
                8 => 24,
                _ => return None,
            },
            b'd' | b'o' | b'u' | b'x' => {
                let k = [1, 2, 4, 8].iter().position(|n| *n == size.unwrap_or(4))?;
                match c {
                    b'd' => [4, 6, 11, 20][k],
                    b'u' => [3, 5, 10, 20][k],
                    b'o' => [3, 6, 11, 22][k],
                    _ => [2, 4, 8, 16][k],
                }
            }
            _ => return None,
        };
        v.push(Kind { c, size: size.unwrap_or(if c == b'f' { 8 } else { 4 }), wide });
    }
    (!v.is_empty()).then_some(v)
}

/// The names of the first 33 bytes and of DEL (POSIX, `-t a`).
const NAMES: [&str; 33] = [
    "nul", "soh", "stx", "etx", "eot", "enq", "ack", "bel", "bs", "ht", "nl", "vt", "ff", "cr", "so", "si", "dle", "dc1", "dc2", "dc3", "dc4", "nak", "syn", "etb", "can",
    "em", "sub", "esc", "fs", "gs", "rs", "us", "sp",
];

fn item(k: Kind, b: &[u8]) -> Vec<u8> {
    let mut w = [0u8; 8];
    w[..b.len()].copy_from_slice(b);
    let v = u64::from_le_bytes(w);
    let bits = 64 - 8 * k.size as u32;
    let s = match k.c {
        b'a' => match b[0] & 127 {
            127 => "del".into(),
            c if c <= 32 => NAMES[usize::from(c)].into(),
            c => char::from(c).to_string(),
        },
        b'c' => match b[0] {
            0 => "\\0".into(),
            7 => "\\a".into(),
            8 => "\\b".into(),
            12 => "\\f".into(),
            10 => "\\n".into(),
            13 => "\\r".into(),
            9 => "\\t".into(),
            11 => "\\v".into(),
            c @ 32..=126 => char::from(c).to_string(),
            c => format!("{c:03o}"),
        },
        b'd' => (((v << bits) as i64) >> bits).to_string(),
        b'u' => v.to_string(),
        b'o' => format!("{v:0w$o}", w = k.wide),
        b'x' => format!("{v:0w$x}", w = k.wide),
        _ if k.size == 4 => return Form { precision: Some(8), ..Form::default() }.float(b'g', f64::from(f32::from_bits(v as u32))),
        _ => return Form { precision: Some(17), ..Form::default() }.float(b'g', f64::from_bits(v)),
    };
    s.into_bytes()
}

/// `10`, `0x1f`, `017`, with b (512), k or m after it.
fn od_number(v: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(v).ok()?;
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).ok();
    }
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    let by = match &s[n..] {
        "" => 1,
        "b" => 512,
        "k" | "K" => 1 << 10,
        "m" | "M" => 1 << 20,
        _ => return None,
    };
    let d = &s[..n];
    let v = if d.len() > 1 && d.starts_with('0') { u64::from_str_radix(d, 8) } else { d.parse() };
    v.ok()?.checked_mul(by)
}

pub fn od(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("format=", 't'), ("address-radix=", 'A'), ("skip-bytes=", 'j'), ("read-bytes=", 'N'), ("output-duplicates", 'v'), ("width?", 'w')];
    let p = options("od", args, &Spec { short: "t:A:j:N:vbcdosxw::", long, first: false })?;
    let bad = |o: char, v: &[u8]| usage("od", &format!("-{o} cannot be '{}'", shown(v)), &format!("-{o} เป็น '{}' ไม่ได้", shown(v)));
    let mut ks = Vec::new();
    let (mut radix, mut skip, mut most, mut wide) = (b'o', 0, u64::MAX, 16usize);
    for (c, v) in &p.opts {
        match c {
            't' => ks.extend(kinds(v).ok_or_else(|| bad('t', v))?),
            'b' => ks.extend(kinds(b"o1").unwrap_or_default()),
            'c' => ks.extend(kinds(b"c").unwrap_or_default()),
            'd' => ks.extend(kinds(b"u2").unwrap_or_default()),
            'o' => ks.extend(kinds(b"o2").unwrap_or_default()),
            's' => ks.extend(kinds(b"d2").unwrap_or_default()),
            'x' => ks.extend(kinds(b"x2").unwrap_or_default()),
            'A' => radix = *v.first().filter(|_| matches!(&v[..], b"d" | b"o" | b"x" | b"n")).ok_or_else(|| bad('A', v))?,
            'j' => skip = od_number(v).ok_or_else(|| bad('j', v))?,
            'N' => most = od_number(v).ok_or_else(|| bad('N', v))?,
            'w' => wide = if v.is_empty() { 32 } else { od_number(v).filter(|n| (1..=65_536).contains(n)).ok_or_else(|| bad('w', v))? as usize },
            _ => {}
        }
    }
    if ks.is_empty() {
        ks = kinds(b"o2").unwrap_or_default();
    }
    let big = ks.iter().map(|k| k.size).max().unwrap_or(1);
    if wide % big != 0 {
        return Err(bad('w', wide.to_string().as_bytes()));
    }
    // columns of the largest item, wide enough for every kind: they stand under one another
    let col = ks.iter().map(|k| (k.wide + 1) * (big / k.size)).max().unwrap_or(0);
    let address = |n: u64| match radix {
        b'd' => format!("{n:07}"),
        b'o' => format!("{n:07o}"),
        b'x' => format!("{n:06x}"),
        _ => String::new(),
    };
    let mut out = Out::new("od");
    let mut names = p.rest.iter().rev().cloned().collect::<Vec<_>>();
    if names.is_empty() {
        names.push("-".into());
    }
    let mut code = 0;
    let mut now: Option<std::fs::File> = None;
    let mut any = false;
    let mut b = vec![0u8; 64 * 1024 / wide * wide.max(1)];
    if b.is_empty() {
        b = vec![0u8; wide];
    }
    // all the files as one; what is skipped may be more than the first of them
    let mut read = |b: &mut [u8], out: &mut Out| -> usize {
        let mut n = 0;
        while n < b.len() {
            if now.is_none() {
                let Some(f) = names.pop() else { break };
                match open(&f) {
                    Ok(h) => {
                        now = Some(h);
                        any = true;
                    }
                    Err(e) => {
                        out.flush();
                        say_of("od", bytes(&f), &e);
                        code = 1;
                        continue;
                    }
                }
            }
            match now.as_mut().map(|h| piece(h, &mut b[n..])) {
                Some(Ok(k)) if k > 0 => n += k,
                Some(Err(e)) => {
                    out.flush();
                    say("od", &why(&e));
                    code = 1;
                    now = None;
                }
                _ => now = None,
            }
        }
        n
    };
    let mut at = 0u64;
    while at < skip {
        let n = ((skip - at) as usize).min(b.len());
        let k = read(&mut b[..n], &mut out);
        at += k as u64;
        if k < n {
            out.flush();
            say("od", "less there than is to be passed over");
            return Ok(1);
        }
    }
    let mut last: Option<Vec<u8>> = None;
    let mut starred = false;
    loop {
        let n = (b.len() as u64).min(most) as usize;
        let k = read(&mut b[..n], &mut out);
        most -= k as u64;
        for l in b[..k].chunks(wide) {
            if l.len() == wide && !p.has('v') && last.as_deref() == Some(l) {
                if !starred {
                    out.line(b"*");
                    starred = true;
                }
                at += l.len() as u64;
                continue;
            }
            starred = false;
            for (i, kd) in ks.iter().enumerate() {
                let a = address(at);
                let mut t = if i == 0 { a.into_bytes() } else { vec![b' '; a.len()] };
                let per = big / kd.size;
                for (j, x) in l.chunks(kd.size).enumerate() {
                    let s = item(*kd, x);
                    // the places over, spread before the items of a column
                    let end = (col * (j % per + 1)) / per + col * (j / per);
                    let from = (col * (j % per)) / per + col * (j / per);
                    t.resize(t.len() + (end - from).saturating_sub(s.len()), b' ');
                    t.extend(s);
                }
                out.line(&t);
            }
            at += l.len() as u64;
            last = Some(l.to_vec());
        }
        if k < n || most == 0 {
            break;
        }
    }
    if radix != b'n' && (any || code == 0) {
        out.line(address(at).as_bytes());
    }
    Ok(out.done(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_a_list() {
        let h = "0563bdc5da68918bf25a523131697645";
        let of = |l: &str| listed(l.as_bytes(), 32).map(|x| String::from_utf8(x.1).unwrap());
        assert_eq!(of(&format!("{h}  a b.txt")).as_deref(), Some("a b.txt"));
        assert_eq!(of(&format!("{h} *a")).as_deref(), Some("a"));
        assert_eq!(of(&format!("\\{h}  a\\nb\\\\c")).as_deref(), Some("a\nb\\c"));
        assert_eq!(of(&format!("{h}  a\\nb")).as_deref(), Some("a\\nb"));
        for b in ["", "x  a", h, &format!("{h} a"), &format!("{h}  "), &format!("{h}0  a"), &format!("\\{h}  a\\"), &format!("z{}  a", &h[1..])] {
            assert_eq!(of(b), None, "{b}");
        }
    }

    #[test]
    fn base64_by_rfc_4648() {
        let read = |s: &str| {
            let mut v = Vec::new();
            let mut r = Read64::default();
            // a piece at a time as well as at once
            s.bytes().try_for_each(|b| r.add(&[b], &mut v)).ok()?;
            (r.n == 0 && r.pads == 0).then_some(v)
        };
        for (a, b) in [("", ""), ("Zg==", "f"), ("Zm8=", "fo"), ("Zm9v", "foo"), ("Zm9v\nYg==\n", "foob"), ("Zg==Zg==", "ff")] {
            assert_eq!(read(a).as_deref(), Some(b.as_bytes()), "{a}");
        }
        for b in ["Z", "Zg", "Zg=", "Zm8", "=", "Z===", "Zm9v=", "Zg=v", "Zm 9v", "Zg===", "!"] {
            assert_eq!(read(b), None, "{b}");
        }
    }

    #[test]
    fn kinds_of_od() {
        assert_eq!(kinds(b"x1").unwrap(), [Kind { c: b'x', size: 1, wide: 2 }]);
        assert_eq!(kinds(b"xCu2c").unwrap().iter().map(|k| (k.c, k.size)).collect::<Vec<_>>(), [(b'x', 1), (b'u', 2), (b'c', 1)]);
        assert_eq!(kinds(b"d").unwrap()[0].size, 4);
        for b in [&b""[..], b"q", b"x3", b"c1", b"f2", b"x99999999999999999999"] {
            assert_eq!(kinds(b), None);
        }
        assert_eq!([od_number(b"0x10"), od_number(b"010"), od_number(b"2b"), od_number(b"0"), od_number(b"x"), od_number(b"")], [Some(16), Some(8), Some(1024), Some(0), None, None]);
        assert_eq!(item(Kind { c: b'd', size: 2, wide: 6 }, &[0xfe, 0xff]), b"-2");
    }
}
