//! `cat`, `head`, `tail`, `wc`, `tee`: files read through. What is read is never held whole: `tail` of a file reads from its
//! end, of a pipe holds only what may still be wanted.

use crate::util::*;
use phai_sys::at::{self, Dir};
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, IsTerminal, Read, Seek, SeekFrom, Write};

const PIECE: usize = 128 * 1024;

/// The file `name`, `-` for stdin.
pub fn open(name: &OsStr) -> io::Result<File> {
    if name == "-" {
        return Ok(stdin_raw());
    }
    let f = Dir::HERE.open(name, at::O_RDONLY | at::O_NOCTTY, 0)?;
    if f.metadata()?.is_dir() {
        return Err(io::Error::from_raw_os_error(21));
    }
    Ok(f)
}

/// The next piece; a signal between is not its end.
pub fn piece(f: &mut impl Read, b: &mut [u8]) -> io::Result<usize> {
    loop {
        match f.read(b) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            r => return r,
        }
    }
}

fn given(p: &Parsed) -> Vec<OsString> {
    if p.rest.is_empty() {
        vec!["-".into()]
    } else {
        p.rest.clone()
    }
}

pub fn cat(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("number", 'n'), ("number-nonblank", 'b'), ("show-nonprinting", 'v'), ("show-tabs", 't'), ("show-ends", 'E'), ("show-all", 'A'), ("squeeze-blank", 's')];
    let p = options("cat", args, &Spec { short: "nbvteAETsu", long, first: false })?;
    let has = |s: &str| p.last_of(s).is_some();
    let (number, some, ends, tabs, seen, squeeze) = (has("nb"), has("b"), has("eAE"), has("tAT"), has("vteA"), has("s"));
    let as_is = !(number || ends || tabs || seen || squeeze);
    let mut out = Out::new("cat");
    let own = phai_sys::procs::again(&io::stdout()).and_then(|f| f.metadata()).ok();
    let mut code = 0;
    let (mut line, mut start, mut blank) = (0u64, true, 0u32);
    for f in given(&p) {
        let r = (|| -> io::Result<()> {
            use std::os::unix::fs::MetadataExt;
            let mut h = open(&f)?;
            if let (Some(o), Ok(m)) = (&own, h.metadata()) {
                // a file added to its own end would never end
                if o.is_file() && (o.dev(), o.ino()) == (m.dev(), m.ino()) && m.len() > 0 && h.stream_position().is_ok_and(|at| at < m.len()) {
                    return Err(io::Error::other("is what is being written: left out"));
                }
            }
            let mut b = vec![0u8; PIECE];
            loop {
                let n = piece(&mut h, &mut b)?;
                if n == 0 {
                    return Ok(());
                }
                if as_is {
                    out.put(&b[..n]);
                    out.flush();
                    continue;
                }
                for &c in &b[..n] {
                    if start {
                        blank = if c == b'\n' { blank + 1 } else { 0 };
                        if squeeze && blank > 1 {
                            continue;
                        }
                        if number && !(some && c == b'\n') {
                            line += 1;
                            out.put(format!("{line:>6}\t").as_bytes());
                        }
                    }
                    start = c == b'\n';
                    match c {
                        b'\n' => out.put(if ends { b"$\n" } else { b"\n" }),
                        b'\t' if tabs => out.put(b"^I"),
                        b'\t' => out.put(b"\t"),
                        _ if seen => out.put(&visible(c)),
                        _ => out.put(&[c]),
                    }
                }
                out.flush();
            }
        })();
        if let Err(e) = r {
            out.flush();
            say_of("cat", bytes(&f), &e);
            code = 1;
        }
    }
    Ok(out.done(code))
}

/// `^A`, `M-a`, `^?`.
fn visible(c: u8) -> Vec<u8> {
    let mut v = Vec::new();
    let mut c = c;
    if c >= 128 {
        v.extend_from_slice(b"M-");
        c -= 128;
    }
    match c {
        127 => v.extend_from_slice(b"^?"),
        0..=31 => v.extend_from_slice(&[b'^', c + 64]),
        _ => v.push(c),
    }
    v
}

/// `-5`, and for tail `+5` too, as people have always typed them.
fn old_form(args: &[OsString], plus: bool) -> Vec<OsString> {
    let mut out: Vec<OsString> = Vec::new();
    let mut ended = false;
    let mut value = false;
    for (i, a) in args.iter().enumerate() {
        let b = bytes(a);
        ended |= b == b"--";
        let number = b.len() > 1 && b[1].is_ascii_digit() && (b[0] == b'-' || plus && b[0] == b'+' && i == 0);
        if !ended && !value && number {
            out.push("-n".into());
            out.push(os(if b[0] == b'-' { &b[1..] } else { b }));
        } else {
            out.push(a.clone());
        }
        value = !ended && b.len() > 1 && b[0] == b'-' && matches!(b[b.len() - 1], b'n' | b'c' | b's') && !b.starts_with(b"--");
    }
    out
}

/// How much is wanted: `+` from there on, `-` counted from the other end.
fn amount(cmd: &str, s: &[u8]) -> Result<(u8, u64), i32> {
    let (sign, d) = match s.first() {
        Some(c @ (b'+' | b'-')) => (*c, &s[1..]),
        _ => (0, s),
    };
    size(d).map(|n| (sign, n)).ok_or_else(|| {
        say(cmd, &format!("not a number: '{}'", shown(s)));
        1
    })
}

fn title(out: &mut Out, f: &OsStr, first: &mut bool) {
    if !*first {
        out.put(b"\n");
    }
    *first = false;
    out.put(b"==> ");
    out.put(if f == "-" { b"standard input" } else { bytes(f) });
    out.put(b" <==\n");
}

pub fn head(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("lines=", 'n'), ("bytes=", 'c'), ("quiet", 'q'), ("silent", 'q'), ("verbose", 'v')];
    let p = options("head", &old_form(args, false), &Spec { short: "n:c:qv", long, first: false })?;
    let lines = p.last_of("nc") != Some('c');
    let (sign, n) = p.last_of("nc").map_or(Ok((0, 10)), |c| amount("head", p.value(c).unwrap_or_default()))?;
    let files = given(&p);
    let titles = p.last_of("qv").map_or(files.len() > 1, |c| c == 'v');
    let mut out = Out::new("head");
    let (mut code, mut first) = (0, true);
    for f in &files {
        let r = open(f).and_then(|mut h| {
            if titles {
                title(&mut out, f, &mut first);
            }
            if sign == b'-' {
                all_but(&mut h, n, lines, &mut out)
            } else {
                first_of(&mut h, n, lines, &mut out)
            }
        });
        if let Err(e) = r {
            out.flush();
            say_of("head", bytes(f), &e);
            code = 1;
        }
    }
    Ok(out.done(code))
}

fn first_of(h: &mut File, n: u64, lines: bool, out: &mut Out) -> io::Result<()> {
    let mut left = n;
    let mut b = vec![0u8; if lines { 16 * 1024 } else { PIECE }];
    while left > 0 {
        let want = if lines { b.len() } else { b.len().min(usize::try_from(left).unwrap_or(usize::MAX)) };
        let got = piece(h, &mut b[..want])?;
        if got == 0 {
            break;
        }
        let mut use_ = got;
        if lines {
            for (i, &c) in b[..got].iter().enumerate() {
                if c == b'\n' {
                    left -= 1;
                    if left == 0 {
                        use_ = i + 1;
                        break;
                    }
                }
            }
        } else {
            left -= got as u64;
        }
        out.put(&b[..use_]);
        if use_ < got {
            // what was read past it is given back, for the next to read the same input (`{ head -n 1; cat; } < f`)
            let _ = h.seek(SeekFrom::Current(use_ as i64 - got as i64));
        }
    }
    out.flush();
    Ok(())
}

fn all_but(h: &mut File, n: u64, lines: bool, out: &mut Out) -> io::Result<()> {
    let mut held = Held::new(n, lines);
    let mut b = vec![0u8; PIECE];
    loop {
        let got = piece(h, &mut b)?;
        if got == 0 {
            break;
        }
        held.take(&b[..got], |old| out.put(old));
    }
    // of what is held, what comes before the last N
    let (keep, all) = held.last();
    let cut = all.iter().map(|p| p.len()).sum::<usize>() - keep;
    let mut seen = 0;
    for p in &all {
        let to = cut.saturating_sub(seen).min(p.len());
        out.put(&p[..to]);
        seen += p.len();
    }
    Ok(())
}

/// The end of what is read, no more of it than the last N lines or bytes may need.
struct Held {
    pieces: VecDeque<(Vec<u8>, u64)>,
    n: u64,
    sum: u64,
    lines: bool,
}

impl Held {
    fn new(n: u64, lines: bool) -> Held {
        Held { pieces: VecDeque::new(), n, sum: 0, lines }
    }
    fn take(&mut self, b: &[u8], mut past: impl FnMut(&[u8])) {
        let count = if self.lines { b.iter().filter(|&&c| c == b'\n').count() } else { b.len() } as u64;
        self.sum += count;
        match self.pieces.back_mut() {
            // small pieces from a slow pipe put together
            Some(l) if l.0.len() + b.len() <= PIECE => {
                l.0.extend_from_slice(b);
                l.1 += count;
            }
            _ => self.pieces.push_back((b.to_vec(), count)),
        }
        while self.pieces.front().is_some_and(|f| self.sum - f.1 > self.n) {
            if let Some(f) = self.pieces.pop_front() {
                self.sum -= f.1;
                past(&f.0);
            }
        }
    }
    /// How many bytes at the end are the last N, and all that is held.
    fn last(self) -> (usize, Vec<Vec<u8>>) {
        let all: Vec<Vec<u8>> = self.pieces.into_iter().map(|p| p.0).collect();
        let long: usize = all.iter().map(Vec::len).sum();
        if !self.lines {
            return (long.min(usize::try_from(self.n).unwrap_or(usize::MAX)), all);
        }
        if self.n == 0 {
            return (0, all);
        }
        let (mut seen, mut back) = (0, 0);
        for p in all.iter().rev() {
            for &c in p.iter().rev() {
                // the newline at the very end closes the last line, begins none
                if c == b'\n' && back > 0 {
                    seen += 1;
                    if seen == self.n {
                        return (back, all);
                    }
                }
                back += 1;
            }
        }
        (long, all)
    }
}

pub fn tail(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("lines=", 'n'), ("bytes=", 'c'), ("quiet", 'q'), ("silent", 'q'), ("verbose", 'v'), ("follow", 'f'), ("retry", 'F'), ("sleep-interval=", 's')];
    let p = options("tail", &old_form(args, true), &Spec { short: "n:c:qvfFs:", long, first: false })?;
    let lines = p.last_of("nc") != Some('c');
    let (sign, n) = p.last_of("nc").map_or(Ok((0, 10)), |c| amount("tail", p.value(c).unwrap_or_default()))?;
    let pause = match p.value('s') {
        None => 1.0,
        Some(s) => std::str::from_utf8(s).ok().and_then(|s| s.parse::<f64>().ok()).filter(|v| (0.0..1e6).contains(v)).ok_or_else(|| {
            say("tail", &format!("not a number: '{}'", shown(s)));
            1
        })?,
    };
    let (follow, retry) = (p.last_of("fF").is_some(), p.has('F'));
    let files = given(&p);
    let titles = p.last_of("qv").map_or(files.len() > 1, |c| c == 'v');
    let mut out = Out::new("tail");
    let (mut code, mut first) = (0, true);
    let mut open_ones: Vec<(OsString, Option<File>)> = Vec::new();
    for f in &files {
        let r = open(f).and_then(|mut h| {
            if titles {
                title(&mut out, f, &mut first);
            }
            if sign == b'+' {
                skip(&mut h, n.saturating_sub(1), lines, &mut out)?;
            } else {
                last_of(&mut h, n, lines, &mut out)?;
            }
            Ok(h)
        });
        match r {
            Ok(h) => open_ones.push((f.clone(), Some(h))),
            Err(e) => {
                out.flush();
                say_of("tail", bytes(f), &e);
                code = 1;
                if retry && f != "-" {
                    open_ones.push((f.clone(), None));
                }
            }
        }
    }
    out.flush();
    if !follow {
        return Ok(out.done(code));
    }
    // a pipe on stdin that has ended is not waited on
    open_ones.retain(|(n, h)| n != "-" || h.as_ref().is_some_and(|h| h.metadata().is_ok_and(|m| m.is_file()) || h.is_terminal()));
    let mut last = open_ones.len().saturating_sub(1);
    let mut b = vec![0u8; PIECE];
    while !open_ones.is_empty() {
        std::thread::sleep(std::time::Duration::from_secs_f64(pause));
        for i in 0..open_ones.len() {
            let (name, h) = &mut open_ones[i];
            loop {
                if let Some(h) = h {
                    // cut short: read again from its beginning
                    if let (Ok(m), Ok(at)) = (h.metadata(), h.stream_position()) {
                        if m.is_file() && m.len() < at {
                            say("tail", &format!("{}: cut short, read from its beginning", shown(bytes(name))));
                            let _ = h.seek(SeekFrom::Start(0));
                        }
                    }
                    while let Ok(n @ 1..) = piece(h, &mut b) {
                        if titles && last != i {
                            title(&mut out, name, &mut first);
                            last = i;
                        }
                        out.put(&b[..n]);
                    }
                }
                // -F: the name is another file now (a log turned over); the old one was read to its end first
                if !retry || name == "-" {
                    break;
                }
                let id = |m: std::fs::Metadata| {
                    use std::os::unix::fs::MetadataExt;
                    (m.dev(), m.ino())
                };
                let now = std::fs::metadata(&*name).ok().map(id);
                let ours = h.as_ref().and_then(|h| h.metadata().ok()).map(id);
                if now.is_none() || now == ours {
                    break;
                }
                match open(name) {
                    Ok(n) => {
                        say("tail", &format!("{}: a new file by that name", shown(bytes(name))));
                        *h = Some(n);
                    }
                    Err(_) => break,
                }
            }
        }
        out.flush();
    }
    Ok(out.done(code))
}

fn skip(h: &mut File, n: u64, lines: bool, out: &mut Out) -> io::Result<()> {
    let mut left = n;
    let mut b = vec![0u8; PIECE];
    loop {
        let got = piece(h, &mut b)?;
        if got == 0 {
            return Ok(());
        }
        let mut from = 0;
        if lines {
            while left > 0 && from < got {
                match b[from..got].iter().position(|&c| c == b'\n') {
                    Some(i) => {
                        from += i + 1;
                        left -= 1;
                    }
                    None => from = got,
                }
            }
        } else {
            from = usize::try_from(left).unwrap_or(usize::MAX).min(got);
            left -= from as u64;
        }
        out.put(&b[from..got]);
    }
}

fn last_of(h: &mut File, n: u64, lines: bool, out: &mut Out) -> io::Result<()> {
    let m = h.metadata()?;
    // a file that says how long it is: from its end back (what says 0, as /proc's do, is read through)
    if m.is_file() && m.len() > 0 {
        if let Ok(at) = h.stream_position() {
            let from = if lines { line_back(h, at, m.len(), n)? } else { m.len().saturating_sub(n).max(at) };
            h.seek(SeekFrom::Start(from))?;
            let mut b = vec![0u8; PIECE];
            loop {
                let got = piece(h, &mut b)?;
                if got == 0 {
                    return Ok(());
                }
                out.put(&b[..got]);
            }
        }
    }
    let mut held = Held::new(n, lines);
    let mut b = vec![0u8; PIECE];
    loop {
        let got = piece(h, &mut b)?;
        if got == 0 {
            break;
        }
        held.take(&b[..got], |_| {});
    }
    let (keep, all) = held.last();
    let mut past = all.iter().map(Vec::len).sum::<usize>() - keep;
    for p in &all {
        let c = past.min(p.len());
        past -= c;
        out.put(&p[c..]);
    }
    Ok(())
}

/// Where the last `n` lines begin.
fn line_back(h: &mut File, low: u64, end: u64, n: u64) -> io::Result<u64> {
    if n == 0 {
        return Ok(end);
    }
    let mut b = vec![0u8; 64 * 1024];
    let (mut at, mut seen) = (end, 0);
    while at > low {
        let k = (at - low).min(b.len() as u64);
        at -= k;
        h.seek(SeekFrom::Start(at))?;
        let mut got = 0;
        while got < k as usize {
            let g = piece(h, &mut b[got..k as usize])?;
            if g == 0 {
                break; // cut short meanwhile
            }
            got += g;
        }
        for i in (0..got).rev() {
            if b[i] == b'\n' && at + i as u64 + 1 != end {
                seen += 1;
                if seen == n {
                    return Ok(at + i as u64 + 1);
                }
            }
        }
    }
    Ok(low)
}

#[derive(Default, Clone, Copy)]
struct Counts {
    lines: u64,
    words: u64,
    chars: u64,
    bytes: u64,
    longest: u64,
}

fn count(h: &mut impl Read, long: bool) -> (Counts, io::Result<()>) {
    let mut c = Counts::default();
    let (mut in_word, mut line, mut b) = (false, Vec::new(), vec![0u8; PIECE]);
    let end = |line: &mut Vec<u8>, c: &mut Counts| {
        let mut w = 0;
        for part in line.split_inclusive(|&x| x == b'\t') {
            let tab = part.ends_with(b"\t");
            let part = if tab { &part[..part.len() - 1] } else { part };
            w += part.utf8_chunks().map(|p| p.valid().chars().filter(|c| !c.is_control()).map(char_width).sum::<usize>()).sum::<usize>();
            if tab {
                w = (w / 8 + 1) * 8;
            }
        }
        c.longest = c.longest.max(w as u64);
        line.clear();
    };
    let r = loop {
        let n = match piece(h, &mut b) {
            Ok(0) => break Ok(()),
            Ok(n) => n,
            Err(e) => break Err(e),
        };
        c.bytes += n as u64;
        for &x in &b[..n] {
            c.lines += u64::from(x == b'\n');
            // every byte that begins a character
            c.chars += u64::from(x & 0xC0 != 0x80);
            let space = matches!(x, b' ' | b'\t'..=b'\r');
            c.words += u64::from(!space && !in_word);
            in_word = !space;
            if long {
                if matches!(x, b'\n' | b'\r' | 12) {
                    end(&mut line, &mut c);
                } else {
                    line.push(x);
                }
            }
        }
    };
    end(&mut line, &mut c);
    (c, r)
}

pub fn wc(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("bytes", 'c'), ("chars", 'm'), ("lines", 'l'), ("words", 'w'), ("max-line-length", 'L')];
    let p = options("wc", args, &Spec { short: "cmlwL", long, first: false })?;
    let mut which: Vec<char> = "lwmcL".chars().filter(|c| p.has(*c)).collect();
    if which.is_empty() {
        which = vec!['l', 'w', 'c'];
    }
    let files = given(&p);
    let mut out = Out::new("wc");
    let wide = which.len() > 1 || files.len() > 1;
    let mut row = |c: &Counts, name: Option<&[u8]>| {
        let v: Vec<String> = which
            .iter()
            .map(|w| match w {
                'l' => c.lines,
                'w' => c.words,
                'm' => c.chars,
                'c' => c.bytes,
                _ => c.longest,
            })
            .map(|n| if wide { format!("{n:>9}") } else { n.to_string() })
            .collect();
        out.put(v.join(" ").as_bytes());
        if let Some(n) = name {
            out.put(b" ");
            out.put(n);
        }
        out.put(b"\n");
    };
    let mut all = Counts::default();
    let mut code = 0;
    for f in &files {
        let mut h = match open(f) {
            Ok(h) => h,
            Err(e) => {
                say_of("wc", bytes(f), &e);
                code = 1;
                continue;
            }
        };
        let at = h.stream_position();
        let (c, r) = match (h.metadata(), at, &which[..]) {
            // only its length is asked: the file system knows (but not of /proc and /sys, that say 0 or a page)
            (Ok(m), Ok(at), ['c']) if m.is_file() && m.len() % 4096 != 0 && at <= m.len() => (Counts { bytes: m.len() - at, ..Counts::default() }, Ok(())),
            _ => count(&mut h, p.has('L')),
        };
        if let Err(e) = r {
            say_of("wc", bytes(f), &e);
            code = 1;
        }
        all = Counts { lines: all.lines + c.lines, words: all.words + c.words, chars: all.chars + c.chars, bytes: all.bytes + c.bytes, longest: all.longest.max(c.longest) };
        row(&c, (!p.rest.is_empty()).then(|| bytes(f)));
    }
    if files.len() > 1 {
        row(&all, Some(b"total"));
    }
    Ok(out.done(code))
}

pub fn tee(args: &[OsString]) -> Result<i32, i32> {
    let p = options("tee", args, &Spec { short: "ai", long: &[("append", 'a'), ("ignore-interrupts", 'i')], first: false })?;
    if p.has('i') {
        phai_sys::procs::ignore(2);
    }
    // a reader that has gone leaves the files to be written still
    phai_sys::procs::ignore(13);
    let mut code = 0;
    let mut to: Vec<(Vec<u8>, File)> = Vec::new();
    match phai_sys::procs::again(&io::stdout()) {
        Ok(f) => to.push((b"stdout".to_vec(), f)),
        Err(e) => {
            say_of("tee", b"stdout", &e);
            code = 1;
        }
    }
    for f in &p.rest {
        let how = if p.has('a') { at::O_APPEND } else { at::O_TRUNC };
        match Dir::HERE.open(f, at::O_WRONLY | at::O_CREAT | at::O_NOCTTY | how, 0o666) {
            Ok(h) => to.push((bytes(f).to_vec(), h)),
            Err(e) => {
                say_of("tee", bytes(f), &e);
                code = 1;
            }
        }
    }
    let mut from = stdin_raw();
    let mut b = vec![0u8; PIECE];
    loop {
        match piece(&mut from, &mut b) {
            Ok(0) => break,
            Ok(n) => to.retain_mut(|(name, f)| match f.write_all(&b[..n]) {
                Ok(()) => true,
                Err(e) => {
                    say_of("tee", name, &e);
                    code = 1;
                    false
                }
            }),
            Err(e) => {
                say_of("tee", b"stdin", &e);
                return Ok(1);
            }
        }
        if to.is_empty() {
            break;
        }
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a pipe gives and what a file gives are the same, at every edge of a piece.
    #[test]
    fn the_end_of_a_pipe_and_of_a_file() {
        for text in ["", "a", "a\n", "a\nb", "a\nb\n", "\n", "\n\n", "1\n2\n3\n4\n5\n6"] {
            for n in 0..5 {
                for lines in [true, false] {
                    let mut h = Held::new(n, lines);
                    for b in text.as_bytes().chunks(2) {
                        h.take(b, |_| {});
                    }
                    let (keep, all) = h.last();
                    let all: Vec<u8> = all.concat();
                    let got = String::from_utf8_lossy(&all[all.len() - keep..]).into_owned();
                    let want: String = if lines {
                        let l: Vec<&str> = text.split_inclusive('\n').collect();
                        l[l.len().saturating_sub(n as usize)..].concat()
                    } else {
                        text[text.len().saturating_sub(n as usize)..].into()
                    };
                    assert_eq!(got, want, "{text:?} {n} {lines}");
                    let path = std::env::temp_dir().join(format!("phai-tail-{}", std::process::id()));
                    std::fs::write(&path, text).unwrap();
                    let mut f = File::open(&path).unwrap();
                    if lines {
                        let from = line_back(&mut f, 0, text.len() as u64, n).unwrap();
                        assert_eq!(&text[from as usize..], want, "{text:?} {n}");
                    }
                    std::fs::remove_file(&path).unwrap();
                }
            }
        }
    }

    #[test]
    fn counted() {
        let c = |s: &str| {
            let c = count(&mut s.as_bytes(), true).0;
            (c.lines, c.words, c.chars, c.bytes, c.longest)
        };
        assert_eq!(c("one two\n\nthree"), (2, 3, 14, 14, 7));
        assert_eq!(c("ภาษา ไทย\n"), (1, 2, 9, 23, 8));
        assert_eq!(c("a\tb\n"), (1, 2, 4, 4, 9));
        assert_eq!(c(""), (0, 0, 0, 0, 0));
    }

    #[test]
    fn numbers_in_the_old_form() {
        let a = |v: &[&str], plus| old_form(&v.iter().map(OsString::from).collect::<Vec<_>>(), plus).into_iter().map(|s| s.into_string().unwrap()).collect::<Vec<_>>().join(" ");
        assert_eq!(a(&["-5", "f"], false), "-n 5 f");
        assert_eq!(a(&["-n", "-5", "f"], false), "-n -5 f");
        assert_eq!(a(&["-c", "-5", "--", "-5"], false), "-c -5 -- -5");
        assert_eq!(a(&["+5", "f"], true), "-n +5 f");
        assert_eq!(a(&["f", "+5"], true), "f +5");
    }
}
