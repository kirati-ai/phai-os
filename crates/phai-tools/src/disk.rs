//! `du`, `install`, `dd` and `chroot`.

use super::meta::{make, own_name, same_name};
use super::walk::{self, walk, At, Go, Links, Met, Visit};
use super::who::become_it;
use crate::modes::Mode;
use crate::names::Names;
use crate::util::*;
use phai_sys::at::{self, Dir, O_CREAT, O_EXCL, O_RDONLY, O_WRONLY};
use phai_sys::procs;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;

struct Du {
    out: Out,
    code: i32,
    /// Files with more names than one, counted once.
    seen: HashSet<(u64, u64)>,
    every: bool,
    /// Each name's own count (-l).
    each: bool,
    apparent: bool,
    most: usize,
    one_disk: Option<u64>,
    stay: bool,
    shown: Box<dyn Fn(u64) -> String>,
    /// What each folder on the way holds till now.
    sums: Vec<u64>,
    total: u64,
}

impl Du {
    /// In blocks of 512, or in bytes; None for one that was counted before.
    fn of(&mut self, m: &Met) -> Option<u64> {
        // a folder can be met twice too: given twice, or by two ways (-L)
        if !self.each && (m.st.nlink > 1 || m.st.is_dir()) && !self.seen.insert(m.st.id()) {
            return None;
        }
        Some(if self.apparent { m.st.size } else { m.st.blocks })
    }

    fn say(&mut self, n: u64, path: &[u8]) {
        let l = [(self.shown)(n).as_bytes(), b"\t", path].concat();
        self.out.line(&l);
    }

    fn add(&mut self, n: u64) {
        match self.sums.last_mut() {
            Some(s) => *s = s.saturating_add(n),
            None => self.total = self.total.saturating_add(n),
        }
    }
}

impl Visit for Du {
    fn enter(&mut self, m: &Met) -> Go {
        if m.depth == 0 && self.stay {
            self.one_disk = Some(m.st.dev);
        }
        if self.one_disk.is_some_and(|d| d != m.st.dev) {
            return Go::On;
        }
        let Some(n) = self.of(m) else { return Go::On };
        if m.st.is_dir() {
            self.sums.push(n);
            return Go::In;
        }
        self.add(n);
        if m.depth == 0 || self.every && m.depth <= self.most {
            self.say(n, m.path);
        }
        Go::On
    }

    fn leave(&mut self, m: &Met, _: bool) -> Go {
        let n = self.sums.pop().unwrap_or(0);
        self.add(n);
        if m.depth <= self.most {
            self.say(n, m.path);
        }
        Go::On
    }

    fn trouble(&mut self, path: &[u8], at: At, e: io::Error) {
        self.out.flush();
        say_of("du", path, &e);
        self.code = 1;
        // the folder that could not be gone into was begun
        if at == At::Open {
            if let Some(n) = self.sums.pop() {
                self.add(n);
                self.say(n, path);
            }
        }
    }
}

pub fn du(args: &[OsString]) -> Result<i32, i32> {
    let long = &[
        ("all", 'a'), ("bytes", 'b'), ("dereference", 'L'), ("dereference-args", 'H'), ("max-depth=", 'd'), ("total", 'c'), ("count-links", 'l'), ("summarize", 's'),
        ("one-file-system", 'x'), ("human-readable", 'h'),
    ];
    let p = options("du", args, &Spec { short: "abLHd:clsxhmk", long, first: false })?;
    let mut most = usize::MAX;
    for (c, v) in &p.opts {
        match c {
            's' => most = 0,
            'd' => {
                most = std::str::from_utf8(v).ok().and_then(|v| v.parse().ok()).ok_or_else(|| {
                    say("du", &format!("not a depth: '{}'", shown(v)));
                    1
                })?;
            }
            _ => {}
        }
    }
    let apparent = p.has('b');
    // bytes for -h and -b, else blocks of 512 made whole
    let shown: Box<dyn Fn(u64) -> String> = match (p.last_of("hmk"), apparent) {
        (Some('h'), true) => Box::new(human),
        (Some('h'), _) => Box::new(|n| human(n * 512)),
        (Some('m'), true) => Box::new(|n| n.div_ceil(1 << 20).to_string()),
        (Some('k'), true) => Box::new(|n| n.div_ceil(1 << 10).to_string()),
        (_, true) => Box::new(|n| n.to_string()),
        (Some('m'), _) => Box::new(|n| n.div_ceil(2048).to_string()),
        _ => Box::new(|n| n.div_ceil(2).to_string()),
    };
    let mut d = Du {
        out: Out::new("du"),
        code: 0,
        seen: HashSet::new(),
        every: p.has('a'),
        each: p.has('l'),
        apparent,
        most,
        one_disk: None,
        stay: p.has('x'),
        shown,
        sums: Vec::new(),
        total: 0,
    };
    let links = match p.last_of("LH") {
        Some('L') => Links::Always,
        Some(_) => Links::First,
        None => Links::Never,
    };
    let here = [OsString::from(".")];
    for t in if p.rest.is_empty() { &here[..] } else { &p.rest } {
        d.sums.clear();
        walk(t, links, &mut d);
    }
    if p.has('c') {
        let n = d.total;
        d.say(n, b"total");
    }
    Ok(d.out.done(d.code))
}

pub fn install(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("directory", 'd'), ("group=", 'g'), ("mode=", 'm'), ("owner=", 'o'), ("preserve-timestamps", 'p'), ("strip", 's'), ("target-directory=", 't'), ("verbose", 'v'), ("no-target-directory", 'T')];
    let p = options("install", args, &Spec { short: "cdDspTvo:g:m:t:", long, first: false })?;
    let bad = |w: String| {
        say("install", &w);
        1
    };
    let mode = match p.value('m') {
        None => 0o755,
        Some(m) => Mode::read(m).ok_or_else(|| bad(format!("not rights: '{}'", shown(m))))?.on(0, p.has('d'), 0),
    };
    let names = Names::read();
    let owner = p.value('o').map(|o| names.uid(o).ok_or_else(|| bad(format!("no such person: '{}'", shown(o))))).transpose()?;
    let group = p.value('g').map(|g| names.gid(g).ok_or_else(|| bad(format!("no such group: '{}'", shown(g))))).transpose()?;
    if p.rest.is_empty() {
        return Err(missing("install"));
    }
    let mut out = Out::new("install");
    let mut code = 0;
    if p.has('d') {
        for d in &p.rest {
            let mut made = Vec::new();
            match make(bytes(d), true, None, at::current_umask(), &mut |m| made.push(m.to_vec())) {
                Ok(()) => {
                    if p.has('v') {
                        made.iter().for_each(|m| out.line(format!("folder '{}'", shown(m)).as_bytes()));
                    }
                    let r = if owner.is_some() || group.is_some() { Dir::HERE.chown(d, owner, group, true) } else { Ok(()) };
                    if let Err(e) = r.and_then(|()| Dir::HERE.chmod(d, mode)) {
                        say_of("install", bytes(d), &e);
                        code = 1;
                    }
                }
                Err((w, e)) => {
                    say_of("install", &w, &e);
                    code = 1;
                }
            }
        }
        return Ok(out.done(code));
    }
    let mut from = p.rest.clone();
    let folder = |d: &OsStr| Dir::HERE.stat(d, true).is_ok_and(|s| s.is_dir());
    let (to, into) = match p.value('t') {
        Some(t) => (os(t), true),
        None => {
            if from.len() < 2 {
                return Err(missing("install"));
            }
            let to = from.pop().unwrap_or_default();
            let into = !p.has('T') && (folder(&to) || from.len() > 1 || bytes(&to).ends_with(b"/"));
            (to, into)
        }
    };
    if p.has('D') {
        let d = if into { bytes(&to) } else { folder_of(bytes(&to)) };
        if let Err((w, e)) = make(d, true, None, at::current_umask(), &mut |_| {}) {
            say_of("install", &w, &e);
            return Ok(1);
        }
    }
    if into && !folder(&to) {
        // never a file by that name, one put over another
        say("install", &format!("{}: not a folder", shown(bytes(&to))));
        return Ok(1);
    }
    for f in &from {
        let t = if into { join(bytes(&to), last_name(bytes(f))) } else { bytes(&to).to_vec() };
        let how = One { mode, owner, group, keep_time: p.has('p'), strip: p.has('s') };
        match one(f, &os(&t), &how) {
            Ok(()) => {
                if p.has('v') {
                    out.line(format!("'{}' -> '{}'", shown(bytes(f)), shown(&t)).as_bytes());
                }
            }
            Err((w, e)) => {
                out.flush();
                say_of("install", &w, &e);
                code = 1;
            }
        }
    }
    Ok(out.done(code))
}

struct One {
    mode: u32,
    owner: Option<u32>,
    group: Option<u32>,
    keep_time: bool,
    strip: bool,
}

/// One file, whole beside its place first and then put there at once: a program that runs is never written into, and what
/// stood there stays until the new one is all there.
fn one(from: &OsStr, to: &OsStr, how: &One) -> Result<(), (Vec<u8>, io::Error)> {
    let f = |e: io::Error| (bytes(from).to_vec(), e);
    let t = |e: io::Error| (bytes(to).to_vec(), e);
    let st = Dir::HERE.stat(from, true).map_err(f)?;
    if st.is_dir() {
        return Err(f(io::Error::from_raw_os_error(21)));
    }
    if let Ok(o) = Dir::HERE.stat(to, false) {
        if o.is_dir() {
            return Err(t(io::Error::from_raw_os_error(21)));
        }
        if o.id() == st.id() || same_name(from, to) {
            return Err(f(io::Error::other("the same file")));
        }
    }
    let mut h = Dir::HERE.open(from, O_RDONLY, 0).map_err(f)?;
    let (dir, name) = walk::beside(to).map_err(t)?;
    let mut made = None;
    for _ in 0..1000 {
        let n = own_name();
        match dir.open(&n, O_WRONLY | O_CREAT | O_EXCL, 0o600) {
            Ok(w) => {
                made = Some((n, w));
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(t(e)),
        }
    }
    let Some((n, mut w)) = made else { return Err(t(io::Error::from_raw_os_error(17))) };
    let r = (|| {
        io::copy(&mut h, &mut w)?;
        if how.strip {
            let path = os(&join(folder_of(bytes(to)), bytes(&n)));
            match std::process::Command::new("strip").arg(&path).status() {
                Ok(s) if s.success() => {}
                Ok(_) => return Err(io::Error::other("strip could not do it")),
                Err(e) => return Err(io::Error::other(format!("strip: {}", why(&e)))),
            }
            // strip may have put another file there
            w = dir.open(&n, O_WRONLY, 0)?;
        }
        if how.owner.is_some() || how.group.is_some() {
            dir.chown(&n, how.owner, how.group, false)?;
        }
        // after the owner: a change of owner takes set-user-id away
        at::set_rights(&w, how.mode)?;
        if how.keep_time {
            dir.set_times(&n, st.atime, st.mtime, false)?;
        }
        dir.rename(&n, &dir, &name)
    })();
    if r.is_err() {
        let _ = dir.remove(&n, false);
    }
    r.map_err(t)
}

/// `4`, `1k`, `2x3x512`.
fn dd_number(v: &[u8]) -> Option<u64> {
    v.split(|c| *c == b'x').map(size).try_fold(1u64, |a, n| a.checked_mul(n?)).filter(|n| *n <= i64::MAX as u64)
}

/// A buffer whose bytes begin where a disk read around the cache wants them.
struct Piece {
    b: Vec<u8>,
    from: usize,
    len: usize,
}

impl Piece {
    fn new(len: usize) -> Option<Piece> {
        let mut b = Vec::new();
        b.try_reserve_exact(len + 4096).ok()?;
        b.resize(len + 4096, 0);
        let from = b.as_ptr().align_offset(4096).min(4096);
        Some(Piece { b, from, len })
    }

    fn all(&mut self) -> &mut [u8] {
        &mut self.b[self.from..self.from + self.len]
    }
}

pub fn dd(args: &[OsString]) -> Result<i32, i32> {
    if args.iter().any(|a| matches!(bytes(a), b"--help" | b"--th")) {
        options("dd", args, &Spec { short: "", long: &[], first: false })?;
    }
    let (mut from, mut to) = (None, None);
    let (mut ibs, mut obs, mut bs) = (512u64, 512u64, None);
    let (mut count, mut skip, mut seek) = (None, 0u64, 0u64);
    let (mut conv, mut iflag, mut oflag): (Vec<&'static str>, Vec<&'static str>, Vec<&'static str>) = (Vec::new(), Vec::new(), Vec::new());
    let mut status = "";
    let mut a = args;
    if a.first().is_some_and(|x| x == "--") {
        a = &a[1..];
    }
    for x in a {
        let b = bytes(x);
        let Some(i) = b.iter().position(|c| *c == b'=') else {
            return Err(usage("dd", &format!("'{}' is not NAME=VALUE", shown(b)), &format!("'{}' ต้องเป็นรูป ชื่อ=ค่า", shown(b))));
        };
        let (k, v) = (&b[..i], &b[i + 1..]);
        let n = || {
            dd_number(v).ok_or_else(|| {
                say("dd", &format!("not a number: '{}'", shown(v)));
                1
            })
        };
        let some = |n: u64| {
            if n == 0 || n > 1 << 30 {
                say("dd", &format!("a block is 1 byte to 1 GiB, not '{}'", shown(v)));
                return Err(1);
            }
            Ok(n)
        };
        let list = |to: &mut Vec<&'static str>, all: &'static [&'static str]| -> Result<(), i32> {
            for w in v.split(|c| *c == b',').filter(|w| !w.is_empty()) {
                match all.iter().find(|a| a.as_bytes() == w) {
                    Some(a) => to.push(a),
                    None => {
                        say("dd", &format!("{}: '{}' is not known (there are {})", shown(k), shown(w), all.join(",")));
                        return Err(1);
                    }
                }
            }
            Ok(())
        };
        match k {
            b"if" => from = Some(os(v)),
            b"of" => to = Some(os(v)),
            b"ibs" => ibs = some(n()?)?,
            b"obs" => obs = some(n()?)?,
            b"bs" => bs = Some(some(n()?)?),
            b"count" => count = Some(n()?),
            b"skip" | b"iseek" => skip = n()?,
            b"seek" | b"oseek" => seek = n()?,
            b"conv" => list(&mut conv, &["notrunc", "noerror", "sync", "fsync", "fdatasync", "swab", "lcase", "ucase", "excl", "nocreat"])?,
            b"iflag" => list(&mut iflag, &["skip_bytes", "count_bytes", "fullblock", "direct"])?,
            b"oflag" => list(&mut oflag, &["seek_bytes", "append", "direct", "sync", "dsync"])?,
            b"status" => match v {
                b"none" => status = "none",
                b"noxfer" => status = "noxfer",
                b"progress" => status = "",
                _ => {
                    say("dd", &format!("status is none or noxfer, not '{}'", shown(v)));
                    return Ok(1);
                }
            },
            _ => return Err(usage("dd", &format!("'{}=' is not known", shown(k)), &format!("ไม่รู้จัก '{}='", shown(k)))),
        }
    }
    let ic = |l: &[&str], w: &str| l.contains(&w);
    // bs alone: each piece read is written as it is, a short one too (POSIX)
    let plain = bs.is_some() && !conv.iter().any(|c| matches!(*c, "swab" | "lcase" | "ucase"));
    if let Some(b) = bs {
        (ibs, obs) = (b, b);
    }
    let direct = if cfg!(target_arch = "aarch64") { 0o200_000 } else { 0o40_000 };
    let mut r = match &from {
        None => stdin_raw(),
        Some(f) => {
            let x = Dir::HERE.open(f, O_RDONLY | at::O_NOCTTY | if ic(&iflag, "direct") { direct } else { 0 }, 0).and_then(|h| if h.metadata()?.is_dir() { Err(io::Error::from_raw_os_error(21)) } else { Ok(h) });
            x.map_err(|e| {
                say_of("dd", bytes(f), &e);
                1
            })?
        }
    };
    let at_out = if ic(&oflag, "seek_bytes") { Some(seek) } else { seek.checked_mul(obs) }.filter(|n| *n <= i64::MAX as u64);
    let at_in = if ic(&iflag, "skip_bytes") { Some(skip) } else { skip.checked_mul(ibs) }.filter(|n| *n <= i64::MAX as u64);
    let (Some(at_out), Some(at_in)) = (at_out, at_in) else {
        say("dd", "too far");
        return Ok(1);
    };
    let mut w = match &to {
        None => procs::again(&io::stdout()).map_err(|e| {
            say("dd", &why(&e));
            1
        })?,
        Some(t) => {
            let mut fl = O_WRONLY | at::O_NOCTTY;
            if !ic(&conv, "nocreat") {
                fl |= O_CREAT;
            }
            if ic(&conv, "excl") {
                fl |= O_EXCL;
            }
            if ic(&oflag, "append") {
                fl |= 0o2000;
            }
            if ic(&oflag, "direct") {
                fl |= direct;
            }
            if ic(&oflag, "sync") {
                fl |= 0o4_010_000;
            } else if ic(&oflag, "dsync") {
                fl |= 0o10_000;
            }
            let x = Dir::HERE.open(t, fl, 0o666).and_then(|h| {
                // cut where the writing begins: what is before it stays (POSIX)
                if !ic(&conv, "notrunc") && h.metadata()?.is_file() {
                    h.set_len(at_out)?;
                }
                Ok(h)
            });
            x.map_err(|e| {
                say_of("dd", bytes(t), &e);
                1
            })?
        }
    };
    let name_in = from.as_ref().map_or(b"-".to_vec(), |f| bytes(f).to_vec());
    let name_out = to.as_ref().map_or(b"-".to_vec(), |f| bytes(f).to_vec());
    let Some(mut b) = Piece::new(ibs as usize) else {
        say("dd", "not enough memory for such a block");
        return Ok(1);
    };
    let started = std::time::Instant::now();
    // to where the reading begins: by a seek where there can be one, else read and thrown away
    if at_in > 0 {
        let seen = r.metadata().is_ok_and(|m| m.is_file());
        let ok = if seen { r.seek(SeekFrom::Current(at_in as i64)).is_ok() } else { r.seek(SeekFrom::Current(0)).is_ok() && r.seek(SeekFrom::Current(at_in as i64)).is_ok() };
        if !ok {
            if let Err(e) = io::copy(&mut (&mut r).take(at_in), &mut io::sink()) {
                say_of("dd", &name_in, &e);
                return Ok(1);
            }
        }
    }
    if at_out > 0 && !ic(&oflag, "append") && w.seek(SeekFrom::Start(at_out)).is_err() {
        // a tape or a pipe: zeros in the place of what was passed over
        if let Err(e) = io::copy(&mut io::repeat(0).take(at_out), &mut w) {
            say_of("dd", &name_out, &e);
            return Ok(1);
        }
    }
    let mut left = count.map(|c| if ic(&iflag, "count_bytes") { c } else { c.saturating_mul(ibs) });
    let mut blocks = count.filter(|_| !ic(&iflag, "count_bytes"));
    let (mut in_whole, mut in_part, mut out_whole, mut out_part, mut total) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut held: Vec<u8> = Vec::new();
    let mut code = 0;
    let full = ic(&iflag, "fullblock");
    let mut put = |b: &[u8], total: &mut u64| -> io::Result<()> {
        w.write_all(b)?;
        *total += b.len() as u64;
        if b.len() as u64 == obs {
            out_whole += 1;
        } else {
            out_part += 1;
        }
        Ok(())
    };
    let mut wrong = None;
    loop {
        if left == Some(0) || blocks == Some(0) {
            break;
        }
        let want = left.map_or(ibs, |l| l.min(ibs)) as usize;
        let mut n = 0;
        let mut bad = None;
        while n < want {
            match r.read(&mut b.all()[n..want]) {
                Ok(0) => break,
                Ok(k) => {
                    n += k;
                    if !full {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    bad = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = bad {
            say_of("dd", &name_in, &e);
            code = 1;
            if !ic(&conv, "noerror") {
                break;
            }
            // past the bad block; one that cannot be passed would be read for ever
            if r.seek(SeekFrom::Current(ibs as i64 - n as i64)).is_err() {
                break;
            }
            in_part += 1;
            blocks = blocks.map(|c| c - 1);
            left = left.map(|l| l - want as u64);
            if !ic(&conv, "sync") {
                if n == 0 {
                    continue;
                }
            } else {
                b.all()[n..].fill(0);
                n = ibs as usize;
            }
        } else if n == 0 {
            break;
        } else {
            left = left.map(|l| l - n as u64);
            blocks = blocks.map(|c| c - 1);
            if n as u64 == ibs {
                in_whole += 1;
            } else {
                in_part += 1;
                if ic(&conv, "sync") {
                    b.all()[n..].fill(0);
                    n = ibs as usize;
                }
            }
        }
        let d = &mut b.all()[..n];
        if ic(&conv, "swab") {
            d.chunks_exact_mut(2).for_each(|c| c.swap(0, 1));
        }
        if ic(&conv, "lcase") {
            d.make_ascii_lowercase();
        } else if ic(&conv, "ucase") {
            d.make_ascii_uppercase();
        }
        let r = if plain || held.is_empty() && n as u64 == obs {
            put(d, &mut total)
        } else {
            held.extend_from_slice(d);
            let o = obs as usize;
            let whole = held.len() / o * o;
            let r = held[..whole].chunks(o).try_for_each(|c| put(c, &mut total));
            held.drain(..whole);
            r
        };
        if let Err(e) = r {
            wrong = Some(e);
            break;
        }
    }
    if wrong.is_none() && !held.is_empty() {
        wrong = put(&held, &mut total).err();
    }
    if wrong.is_none() && (ic(&conv, "fsync") || ic(&conv, "fdatasync")) {
        wrong = if ic(&conv, "fsync") { w.sync_all() } else { w.sync_data() }.err();
    }
    if let Some(e) = wrong {
        say_of("dd", &name_out, &e);
        code = 1;
    }
    if status != "none" {
        let secs = started.elapsed().as_secs_f64();
        let mut s = format!("{in_whole}+{in_part} records in\n{out_whole}+{out_part} records out\n");
        if status.is_empty() {
            let rate = if secs > 0.0 { (total as f64 / secs) as u64 } else { 0 };
            let b = |n: u64| if n < 1024 { format!("{n}B") } else { format!("{}B", human(n)) };
            s += &format!("{total} bytes ({}) copied, {secs:.6} seconds, {}/s\n", b(total), b(rate));
        }
        let _ = io::stderr().write_all(s.as_bytes());
    }
    Ok(code)
}

pub fn chroot(args: &[OsString]) -> Result<i32, i32> {
    let p = options("chroot", args, &Spec { short: "", long: &[], first: true })?;
    let Some(root) = p.rest.first() else { return Err(missing("chroot")) };
    if let Err(e) = procs::root_at(root) {
        say_of("chroot", bytes(root), &e);
        return Ok(1);
    }
    let mut run = p.rest[1..].to_vec();
    if run.is_empty() {
        run = vec![std::env::var_os("SHELL").filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into()), "-i".into()];
    }
    let mut c = std::process::Command::new(&run[0]);
    c.arg0(&run[0]);
    Ok(become_it("chroot", &run, &mut c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_dd() {
        assert_eq!([dd_number(b"4"), dd_number(b"1k"), dd_number(b"2x3x512"), dd_number(b"1M")], [Some(4), Some(1024), Some(3072), Some(1 << 20)]);
        for b in [&b""[..], b"x", b"4x", b"-1", b"99999999999999999999", b"9999999999999999x9999", b"1q"] {
            assert_eq!(dd_number(b), None);
        }
        let mut p = Piece::new(100).unwrap();
        assert_eq!(p.all().as_ptr() as usize % 4096, 0);
        assert_eq!(p.all().len(), 100);
    }
}
