//! Who and where: `uname`, `hostname`, `id`, `whoami`, `groups`, `pwd`, `env`, `printenv`, `readlink`, `realpath`, `mktemp`,
//! `stat`, `date`, `sleep`, `timeout`, `which`, `nproc`, `tty`.

use super::say::Spec as Form;
use crate::names::Names;
use crate::time::{self, Civil, Clock};
use crate::util::*;
use phai_sys::at::{major, minor, Dir, Stat, Time, O_CREAT, O_EXCL, O_RDWR};
use phai_sys::procs;
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal};
use std::os::unix::process::CommandExt;
use std::process::Command;

const PLAIN: Spec = Spec { short: "", long: &[], first: false };

fn text(cmd: &'static str, s: &[u8]) -> i32 {
    let mut o = Out::new(cmd);
    o.line(s);
    o.done(0)
}

pub fn uname(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("all", 'a'), ("kernel-name", 's'), ("nodename", 'n'), ("kernel-release", 'r'), ("kernel-version", 'v'), ("machine", 'm'), ("processor", 'p'), ("hardware-platform", 'i'), ("operating-system", 'o')];
    let p = options("uname", args, &Spec { short: "asnrvmpio", long, first: false })?;
    if !p.rest.is_empty() {
        return Err(usage("uname", "takes no names", "ไม่รับชื่อ"));
    }
    let n = procs::names().map_err(|e| {
        say("uname", &why(&e));
        1
    })?;
    let mut v: Vec<&[u8]> = Vec::new();
    for (i, c) in "snrvm".chars().enumerate() {
        if p.has('a') || p.has(c) || p.opts.is_empty() && c == 's' {
            v.push(&n[i]);
        }
    }
    // the kernel says nothing of these two
    for c in ['p', 'i'] {
        if p.has(c) {
            v.push(b"unknown");
        }
    }
    if p.has('a') || p.has('o') {
        v.push(b"Linux");
    }
    Ok(text("uname", &v.join(&b' ')))
}

pub fn arch(args: &[OsString]) -> Result<i32, i32> {
    options("arch", args, &PLAIN)?;
    Ok(text("arch", &procs::names().map(|n| n[4].clone()).unwrap_or_default()))
}

pub fn hostname(args: &[OsString]) -> Result<i32, i32> {
    let p = options("hostname", args, &Spec { short: "sF:", long: &[("short", 's'), ("file=", 'F')], first: false })?;
    let new = match (p.value('F'), p.rest.first()) {
        (Some(f), _) => {
            let mut b = Vec::new();
            super::read::open(&os(f)).and_then(|mut h| io::Read::read_to_end(&mut h, &mut b)).map_err(|e| {
                say_of("hostname", f, &e);
                1
            })?;
            // the first line that says something
            Some(b.split(|c| *c == b'\n').map(<[u8]>::trim_ascii).find(|l| !l.is_empty() && !l.starts_with(b"#")).unwrap_or_default().to_vec())
        }
        (None, Some(n)) => Some(bytes(n).to_vec()),
        _ => None,
    };
    let Some(n) = new else {
        let n = procs::names().map(|n| n[1].clone()).unwrap_or_default();
        let n = if p.has('s') { n.split(|c| *c == b'.').next().unwrap_or_default() } else { &n[..] };
        return Ok(text("hostname", n));
    };
    if n.is_empty() || n.len() > 64 {
        say("hostname", "a name is 1 to 64 letters");
        return Ok(1);
    }
    procs::set_host_name(&n).map_or_else(
        |e| {
            say_of("hostname", &n, &e);
            Ok(1)
        },
        |()| Ok(0),
    )
}

/// The groups somebody is in: the first is their own.
fn groups_of(n: &Names, name: &[u8], gid: u32) -> Vec<u32> {
    let mut v = vec![gid];
    for (_, g, people) in &n.groups {
        if people.iter().any(|p| p == name) && !v.contains(g) {
            v.push(*g);
        }
    }
    v
}

pub fn id(args: &[OsString]) -> Result<i32, i32> {
    let p = options("id", args, &Spec { short: "ugGnr", long: &[("user", 'u'), ("group", 'g'), ("groups", 'G'), ("name", 'n'), ("real", 'r')], first: false })?;
    let kinds = ['u', 'g', 'G'].iter().filter(|c| p.has(**c)).count();
    if kinds > 1 {
        return Err(usage("id", "only one of -u -g -G", "ใช้ -u -g -G ได้ทีละอย่าง"));
    }
    if kinds == 0 && (p.has('n') || p.has('r')) {
        return Err(usage("id", "-n and -r go with -u -g or -G", "-n และ -r ใช้คู่กับ -u -g หรือ -G"));
    }
    let n = Names::read();
    let (uid, euid, gid, egid) = procs::who();
    let mut out = Out::new("id");
    let mut code = 0;
    let given: Vec<Option<&OsString>> = if p.rest.is_empty() { vec![None] } else { p.rest.iter().map(Some).collect() };
    for g in given {
        let (u, eu, g, eg, all) = match g {
            None => {
                let mut all = procs::groups().unwrap_or_default();
                all.sort_by_key(|g| *g != egid);
                if !all.contains(&egid) {
                    all.insert(0, egid);
                }
                (uid, euid, gid, egid, all)
            }
            Some(w) => {
                let who = n.person_named(bytes(w)).or_else(|| n.uid(bytes(w)).and_then(|u| n.people.iter().find(|p| p.uid == u)));
                let Some(x) = who else {
                    say("id", &format!("no such person: '{}'", shown(bytes(w))));
                    code = 1;
                    continue;
                };
                (x.uid, x.uid, x.gid, x.gid, groups_of(&n, &x.name, x.gid))
            }
        };
        let one = |v: u32, group: bool| -> Vec<u8> {
            if !p.has('n') {
                v.to_string().into_bytes()
            } else if group {
                n.group_or_number(v)
            } else {
                n.person_or_number(v)
            }
        };
        if p.has('u') {
            out.line(&one(if p.has('r') { u } else { eu }, false));
        } else if p.has('g') {
            out.line(&one(if p.has('r') { g } else { eg }, true));
        } else if p.has('G') {
            out.line(&all.iter().map(|g| one(*g, true)).collect::<Vec<_>>().join(&b' '));
        } else {
            let named = |v: u32, name: Option<&[u8]>| {
                let mut s = v.to_string().into_bytes();
                if let Some(n) = name {
                    s.push(b'(');
                    s.extend_from_slice(n);
                    s.push(b')');
                }
                s
            };
            let mut l = b"uid=".to_vec();
            l.extend(named(u, n.person(u)));
            l.extend_from_slice(b" gid=");
            l.extend(named(g, n.group(g)));
            if eu != u {
                l.extend_from_slice(b" euid=");
                l.extend(named(eu, n.person(eu)));
            }
            if eg != g {
                l.extend_from_slice(b" egid=");
                l.extend(named(eg, n.group(eg)));
            }
            if all.len() > 1 || all.first() != Some(&g) {
                l.extend_from_slice(b" groups=");
                l.extend(all.iter().map(|g| named(*g, n.group(*g))).collect::<Vec<_>>().join(&b','));
            }
            out.line(&l);
        }
    }
    Ok(out.done(code))
}

pub fn whoami(args: &[OsString]) -> Result<i32, i32> {
    options("whoami", args, &PLAIN)?;
    let u = procs::who().1;
    let n = Names::read();
    match n.person(u) {
        Some(n) => Ok(text("whoami", n)),
        None => {
            say("whoami", &format!("nobody is number {u}"));
            Ok(1)
        }
    }
}

pub fn groups(args: &[OsString]) -> Result<i32, i32> {
    let p = options("groups", args, &PLAIN)?;
    let mut a: Vec<OsString> = vec!["-Gn".into()];
    a.extend(p.rest);
    id(&a)
}

pub fn pwd(args: &[OsString]) -> Result<i32, i32> {
    let p = options("pwd", args, &Spec { short: "LP", long: &[("logical", 'L'), ("physical", 'P')], first: false })?;
    let real = |w: &OsStr| Dir::HERE.stat(w, true).map(|s| s.id()).ok();
    // PWD as the shell keeps it, if it is so: from / on, without . and .., and this folder
    if p.last_of("LP") != Some('P') {
        if let Some(w) = std::env::var_os("PWD") {
            let b = bytes(&w);
            if b.starts_with(b"/") && !b.split(|c| *c == b'/').any(|x| x == b"." || x == b"..") && real(&w).is_some() && real(&w) == real(OsStr::new(".")) {
                return Ok(text("pwd", b));
            }
        }
    }
    match std::env::current_dir() {
        Ok(d) => Ok(text("pwd", bytes(d.as_os_str()))),
        Err(e) => {
            say("pwd", &why(&e));
            Ok(1)
        }
    }
}

/// This process becomes the command; back only when it could not: 127 not there, 126 not runnable.
pub fn become_it(cmd: &str, args: &[OsString], c: &mut Command) -> i32 {
    let e = c.args(&args[1..]).exec();
    say_of(cmd, bytes(&args[0]), &e);
    if e.kind() == io::ErrorKind::NotFound {
        127
    } else {
        126
    }
}

pub fn env(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("ignore-environment", 'i'), ("unset=", 'u'), ("null", '0'), ("chdir=", 'C')];
    let mut p = options("env", args, &Spec { short: "iu:0C:", long, first: true })?;
    // a lone - is -i, as it was before there was one
    let empty = p.has('i') || p.rest.first().is_some_and(|a| a == "-");
    if p.rest.first().is_some_and(|a| a == "-") {
        p.rest.remove(0);
    }
    let n = p.rest.iter().take_while(|a| bytes(a).iter().position(|c| *c == b'=').is_some_and(|i| i > 0)).count();
    // as they stand, in their order: a changed one keeps its place
    let mut v: Vec<(OsString, OsString)> = if empty { Vec::new() } else { std::env::vars_os().collect() };
    for (_, u) in p.opts.iter().filter(|o| o.0 == 'u') {
        if u.is_empty() || u.contains(&b'=') {
            say("env", &format!("not a name: '{}'", shown(u)));
            return Ok(125);
        }
        v.retain(|(k, _)| bytes(k) != &u[..]);
    }
    for a in &p.rest[..n] {
        let b = bytes(a);
        let i = b.iter().position(|c| *c == b'=').unwrap_or(0);
        let (k, x) = (os(&b[..i]), os(&b[i + 1..]));
        match v.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = x,
            None => v.push((k, x)),
        }
    }
    let run = &p.rest[n..];
    if run.is_empty() {
        let mut out = Out::new("env");
        for (k, x) in &v {
            out.put(bytes(k));
            out.put(b"=");
            out.put(bytes(x));
            out.put(if p.has('0') { b"\0" } else { b"\n" });
        }
        return Ok(out.done(0));
    }
    let mut c = Command::new(&run[0]);
    if let Some(d) = p.value('C') {
        if let Err(e) = std::env::set_current_dir(os(d)) {
            say_of("env", d, &e);
            return Ok(125);
        }
    }
    c.env_clear().envs(v);
    Ok(become_it("env", run, &mut c))
}

pub fn printenv(args: &[OsString]) -> Result<i32, i32> {
    let p = options("printenv", args, &Spec { short: "0", long: &[("null", '0')], first: false })?;
    let mut out = Out::new("printenv");
    let end: &[u8] = if p.has('0') { b"\0" } else { b"\n" };
    let mut code = 0;
    if p.rest.is_empty() {
        for (k, x) in std::env::vars_os() {
            out.put(bytes(&k));
            out.put(b"=");
            out.put(bytes(&x));
            out.put(end);
        }
    }
    for n in &p.rest {
        match std::env::vars_os().find(|v| v.0 == *n) {
            Some((_, x)) => {
                out.put(bytes(&x));
                out.put(end);
            }
            None => code = 1,
        }
    }
    Ok(out.done(code))
}

/// Which of a path's parts must be there.
#[derive(Clone, Copy, PartialEq)]
pub enum There {
    All,
    AllButLast,
    /// The last may be missing only where a link says it: `readlink -f` as BusyBox answers it.
    BehindLink,
    None,
}

/// A path from / on without links, `.` or `..`. Every link is read here, one part after another, 40 at most.
pub fn real(p: &[u8], there: There) -> io::Result<Vec<u8>> {
    if p.is_empty() {
        return Err(io::Error::from_raw_os_error(2));
    }
    let mut done: Vec<u8> = if p.starts_with(b"/") { Vec::new() } else { bytes(std::env::current_dir()?.as_os_str()).strip_suffix(b"/").map_or_else(|| std::env::current_dir().map(|d| bytes(d.as_os_str()).to_vec()), |s| Ok(s.to_vec()))? };
    let mut todo: Vec<Vec<u8>> = p.split(|c| *c == b'/').rev().map(<[u8]>::to_vec).collect();
    let mut links = 0;
    let mut missing = false;
    let folder = there != There::None && p.ends_with(b"/");
    while let Some(x) = todo.pop() {
        if x.is_empty() || x == b"." {
            continue;
        }
        if x == b".." {
            let n = done.iter().rposition(|c| *c == b'/').unwrap_or(0);
            done.truncate(n);
            continue;
        }
        let last = todo.iter().all(|t| t.is_empty() || t == b".");
        let mut next = done.clone();
        next.push(b'/');
        next.extend_from_slice(&x);
        if missing {
            done = next;
            continue;
        }
        match Dir::HERE.stat(&os(&next), false) {
            Ok(st) if st.is_link() => {
                links += 1;
                if links > 40 {
                    if there == There::None {
                        done = next;
                        continue;
                    }
                    return Err(io::Error::from_raw_os_error(40));
                }
                let t = Dir::HERE.read_link(&os(&next))?;
                let t = bytes(&t);
                if t.starts_with(b"/") {
                    done.clear();
                }
                todo.extend(t.split(|c| *c == b'/').rev().map(<[u8]>::to_vec));
            }
            // a file with more after it is no folder
            Ok(st) if !st.is_dir() && !todo.iter().all(Vec::is_empty) && there != There::None => return Err(io::Error::from_raw_os_error(20)),
            Ok(_) => done = next,
            Err(e) => {
                let gone = e.kind() == io::ErrorKind::NotFound;
                if there == There::None || gone && last && (there == There::AllButLast || there == There::BehindLink && links > 0) {
                    missing = true;
                    done = next;
                } else {
                    return Err(e);
                }
            }
        }
    }
    if done.is_empty() {
        done.push(b'/');
    }
    // a/ is a folder or nothing
    if folder && !missing && !Dir::HERE.stat(&os(&done), true)?.is_dir() {
        return Err(io::Error::from_raw_os_error(20));
    }
    Ok(done)
}

pub fn readlink(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("canonicalize", 'f'), ("canonicalize-existing", 'e'), ("canonicalize-missing", 'm'), ("no-newline", 'n'), ("verbose", 'v'), ("quiet", 'q'), ("silent", 's'), ("zero", 'z')];
    let p = options("readlink", args, &Spec { short: "femnvqsz", long, first: false })?;
    if p.rest.is_empty() {
        return Err(missing("readlink"));
    }
    let mut out = Out::new("readlink");
    let mut code = 0;
    for f in &p.rest {
        let r = match p.last_of("fem") {
            Some('f') => real(bytes(f), There::BehindLink),
            Some('e') => real(bytes(f), There::All),
            Some(_) => real(bytes(f), There::None),
            None => Dir::HERE.read_link(f).map(|t| bytes(&t).to_vec()),
        };
        match r {
            Ok(t) => {
                out.put(&t);
                if !p.has('n') || p.rest.len() > 1 {
                    out.put(if p.has('z') { b"\0" } else { b"\n" });
                }
            }
            Err(e) => {
                code = 1;
                if p.has('v') {
                    out.flush();
                    say("readlink", &format!("{}: {}", shown(bytes(f)), if e.raw_os_error() == Some(22) { "not a link".into() } else { why(&e) }));
                }
            }
        }
    }
    Ok(out.done(code))
}

pub fn realpath(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("canonicalize-existing", 'e'), ("canonicalize-missing", 'm'), ("quiet", 'q'), ("zero", 'z')];
    let p = options("realpath", args, &Spec { short: "eEmqz", long, first: false })?;
    if p.rest.is_empty() {
        return Err(missing("realpath"));
    }
    let mut out = Out::new("realpath");
    let mut code = 0;
    for f in &p.rest {
        let how = match p.last_of("eEm") {
            Some('E') => There::AllButLast,
            Some('m') => There::None,
            _ => There::All,
        };
        match real(bytes(f), how) {
            Ok(t) => {
                out.put(&t);
                out.put(if p.has('z') { b"\0" } else { b"\n" });
            }
            Err(e) => {
                code = 1;
                if !p.has('q') {
                    out.flush();
                    say_of("realpath", bytes(f), &e);
                }
            }
        }
    }
    Ok(out.done(code))
}

pub fn mktemp(args: &[OsString]) -> Result<i32, i32> {
    let p = options("mktemp", args, &Spec { short: "dqutp:", long: &[("directory", 'd'), ("quiet", 'q'), ("dry-run", 'u'), ("tmpdir=", 'p')], first: false })?;
    if p.rest.len() > 1 {
        return Err(usage("mktemp", "one name at most", "บอกชื่อได้ชื่อเดียว"));
    }
    let name = p.rest.first().map_or(&b"tmp.XXXXXX"[..], |n| bytes(n));
    let folder = || std::env::var_os("TMPDIR").filter(|t| !t.is_empty()).map_or_else(|| b"/tmp".to_vec(), |t| bytes(&t).to_vec());
    let dir = match p.value('p') {
        Some(b"") => Some(folder()),
        Some(d) => Some(d.to_vec()),
        None if p.has('t') || p.rest.is_empty() => Some(folder()),
        None => None,
    };
    if dir.is_some() && !p.rest.is_empty() && name.contains(&b'/') && p.has('t') {
        say("mktemp", "with -t it is a name, not a path");
        return Ok(1);
    }
    let name = dir.map_or_else(|| name.to_vec(), |d| join(&d, name));
    // the last run of X: 6 at the least, or others could guess it
    let end = name.iter().rposition(|c| *c == b'X').map_or(0, |i| i + 1);
    let from = name[..end].iter().rposition(|c| *c != b'X').map_or(0, |i| i + 1);
    if end - from < 6 || name[end..].contains(&b'/') {
        if !p.has('q') {
            say("mktemp", &format!("'{}': six X at the least, in the name itself", shown(&name)));
        }
        return Ok(1);
    }
    const LETTERS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut e = io::Error::from_raw_os_error(17);
    for _ in 0..1000 {
        let mut n = name.clone();
        for c in &mut n[from..end] {
            // each letter as likely as any other: 248 and more thrown again
            *c = loop {
                let [r] = phai_sys::random::bytes::<1>();
                if r < 248 {
                    break LETTERS[usize::from(r % 62)];
                }
            };
        }
        let r = if p.has('u') {
            match Dir::HERE.stat(&os(&n), false) {
                Ok(_) => continue,
                Err(_) => Ok(()),
            }
        } else if p.has('d') {
            Dir::HERE.mkdir(&os(&n), 0o700)
        } else {
            Dir::HERE.open(&os(&n), O_RDWR | O_CREAT | O_EXCL, 0o600).map(|_| ())
        };
        match r {
            Ok(()) => return Ok(text("mktemp", &n)),
            Err(x) if x.kind() == io::ErrorKind::AlreadyExists => e = x,
            Err(x) => {
                e = x;
                break;
            }
        }
    }
    if !p.has('q') {
        say_of("mktemp", &name, &e);
    }
    Ok(1)
}

/// What kinds of file systems call themselves, by the magic numbers in linux/magic.h.
fn system_name(k: i64) -> &'static str {
    match k as u32 {
        0xEF53 => "ext2/ext3",
        0x0102_1994 => "tmpfs",
        0x9FA0 => "proc",
        0x6265_6572 => "sysfs",
        0x4D44 => "msdos",
        0x9660 => "isofs",
        0x9123_683E => "btrfs",
        0x5846_5342 => "xfs",
        0x7371_7368 => "squashfs",
        0x794C_7630 => "overlayfs",
        0x6573_5546 => "fuseblk",
        0x6969 => "nfs",
        0xFF53_4D42 => "cifs",
        0xFE53_4D42 => "smb2",
        0x1CD1 => "devpts",
        0x6467_3634 => "debugfs",
        0x6367_7270 => "cgroup2fs",
        0x0027_E0EB => "cgroupfs",
        0x8584_58F6 => "ramfs",
        0xF2F5_2010 => "f2fs",
        0x2011_BAB0 => "exfat",
        0xDE5E_81E4 => "efivarfs",
        0x5054_4452 => "udf",
        0x6165_6676 => "pstore",
        0x7363_6673 => "securityfs",
        _ => "UNKNOWN",
    }
}

/// `%` of `stat -c`: each letter answered by `one`; a width and - or 0 before it as printf has them.
fn filled(f: &[u8], one: &mut dyn FnMut(u8) -> Option<Vec<u8>>) -> Vec<u8> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < f.len() {
        if f[i] != b'%' || i + 1 >= f.len() {
            v.push(f[i]);
            i += 1;
            continue;
        }
        let from = i;
        i += 1;
        let mut s = Form::default();
        while let Some(c) = f.get(i).filter(|c| b"-0+ #".contains(c)) {
            match c {
                b'-' => s.left = true,
                b'0' => s.zero = true,
                b'#' => s.alt = true,
                _ => {}
            }
            i += 1;
        }
        while let Some(d) = f.get(i).filter(|c| c.is_ascii_digit()) {
            s.width = (s.width * 10 + usize::from(d - b'0')).min(10_000);
            i += 1;
        }
        let Some(&k) = f.get(i) else {
            v.extend_from_slice(&f[from..]);
            break;
        };
        i += 1;
        if k == b'%' {
            v.push(b'%');
            continue;
        }
        match one(k) {
            Some(mut t) => {
                if s.alt && k == b'a' && !t.starts_with(b"0") {
                    t.insert(0, b'0');
                }
                v.extend(s.pad("", &t, true));
            }
            None => v.extend_from_slice(&f[from..i]),
        }
    }
    v
}

fn kind_of(st: &Stat) -> &'static str {
    match st.kind() {
        0o100_000 if st.size == 0 => "regular empty file",
        0o100_000 => "regular file",
        0o040_000 => "directory",
        0o120_000 => "symbolic link",
        0o060_000 => "block special file",
        0o020_000 => "character special file",
        0o010_000 => "fifo",
        0o140_000 => "socket",
        _ => "weird file",
    }
}

pub fn stat(args: &[OsString]) -> Result<i32, i32> {
    let p = options("stat", args, &Spec { short: "Lfc:t", long: &[("dereference", 'L'), ("file-system", 'f'), ("format=", 'c'), ("terse", 't')], first: false })?;
    if p.rest.is_empty() {
        return Err(missing("stat"));
    }
    let clock = Clock::here();
    let when = |t: Time| time::format(b"%Y-%m-%d %H:%M:%S.%N %z", t.sec, t.nsec as u32, &clock);
    let names = Names::read();
    let mut out = Out::new("stat");
    let mut code = 0;
    let n = |v: u64| Some(v.to_string().into_bytes());
    for f in &p.rest {
        let mut fail = |out: &mut Out, e: &io::Error| {
            out.flush();
            say_of("stat", bytes(f), e);
            code = 1;
        };
        if p.has('f') {
            let s = match procs::space(f) {
                Ok(s) => s,
                Err(e) => {
                    fail(&mut out, &e);
                    continue;
                }
            };
            let mut one = |k: u8| match k {
                b'n' => Some(bytes(f).to_vec()),
                b'a' => n(s.avail),
                b'b' => n(s.blocks),
                b'c' => n(s.files),
                b'd' => n(s.files_free),
                b'f' => n(s.free),
                b'l' => n(s.name_max),
                b's' => n(s.block),
                b'S' => n(s.fragment),
                b'i' => Some(format!("{:x}", s.id).into_bytes()),
                b't' => Some(format!("{:x}", s.kind).into_bytes()),
                b'T' => Some(system_name(s.kind).as_bytes().to_vec()),
                _ => None,
            };
            let l = match p.value('c') {
                Some(c) => filled(c, &mut one),
                None if p.has('t') => filled(b"%n %i %l %t %s %S %b %f %a %c %d", &mut one),
                None => filled(b"  File: \"%n\"\n    ID: %-8i Namelen: %-7l Type: %T\nBlock size: %-10s\nBlocks: Total: %-10b Free: %-10f Available: %a\nInodes: Total: %-10c Free: %d", &mut one),
            };
            out.line(&l);
            continue;
        }
        let st = match Dir::HERE.stat(f, p.has('L')) {
            Ok(s) => s,
            Err(e) => {
                fail(&mut out, &e);
                continue;
            }
        };
        let link = if st.is_link() { Dir::HERE.read_link(f).ok() } else { None };
        let mut one = |k: u8| match k {
            b'a' => Some(format!("{:o}", st.rights()).into_bytes()),
            b'A' => Some(crate::modes::text(st.mode).into_bytes()),
            b'b' => n(st.blocks),
            b'B' => n(512),
            b'd' => n(st.dev),
            b'D' => Some(format!("{:x}", st.dev).into_bytes()),
            b'f' => Some(format!("{:x}", st.mode).into_bytes()),
            b'F' => Some(kind_of(&st).as_bytes().to_vec()),
            b'g' => n(u64::from(st.gid)),
            b'G' => Some(names.group(st.gid).unwrap_or(b"UNKNOWN").to_vec()),
            b'u' => n(u64::from(st.uid)),
            b'U' => Some(names.person(st.uid).unwrap_or(b"UNKNOWN").to_vec()),
            b'h' => n(st.nlink),
            b'i' => n(st.ino),
            b'n' => Some(bytes(f).to_vec()),
            b'N' => Some(match &link {
                Some(t) => [&b"'"[..], bytes(f), b"' -> '", bytes(t), b"'"].concat(),
                None => bytes(f).to_vec(),
            }),
            b'o' => n(st.blksize),
            b's' => n(st.size),
            b't' => Some(format!("{:x}", major(st.rdev)).into_bytes()),
            b'T' => Some(format!("{:x}", minor(st.rdev)).into_bytes()),
            b'x' => Some(when(st.atime)),
            b'X' => Some(st.atime.sec.to_string().into_bytes()),
            b'y' => Some(when(st.mtime)),
            b'Y' => Some(st.mtime.sec.to_string().into_bytes()),
            b'z' => Some(when(st.ctime)),
            b'Z' => Some(st.ctime.sec.to_string().into_bytes()),
            _ => None,
        };
        let l = if let Some(c) = p.value('c') {
            filled(c, &mut one)
        } else if p.has('t') {
            filled(b"%n %s %b %f %u %g %D %i %h %t %T %X %Y %Z %o", &mut one)
        } else {
            let mut l = filled(if link.is_some() { b"  File: %N\n" } else { b"  File: %n\n" }, &mut one);
            l.extend(filled(b"  Size: %-10s\tBlocks: %-10b IO Block: %-6o %F\n", &mut one));
            l.extend(format!("Device: {:x}h/{}d\tInode: {:<10}  Links: {}", st.dev, st.dev, st.ino, format_args!("{:<5}", st.nlink)).trim_end().bytes());
            if matches!(st.kind(), 0o020_000 | 0o060_000) {
                l.extend(format!("     Device type: {:x},{:x}", major(st.rdev), minor(st.rdev)).bytes());
            }
            l.push(b'\n');
            l.extend(format!("Access: ({:04o}/{})  Uid: ({:>5}/", st.rights(), crate::modes::text(st.mode), st.uid).bytes());
            l.extend(right(names.person(st.uid).unwrap_or(b"UNKNOWN")));
            l.extend(format!(")   Gid: ({:>5}/", st.gid).bytes());
            l.extend(right(names.group(st.gid).unwrap_or(b"UNKNOWN")));
            l.extend_from_slice(b")\n");
            l.extend(filled(b"Access: %x\nModify: %y\nChange: %z", &mut one));
            l
        };
        out.line(&l);
    }
    Ok(out.done(code))
}

/// To the right of 8 columns.
fn right(s: &[u8]) -> Vec<u8> {
    let mut v = vec![b' '; 8usize.saturating_sub(s.len())];
    v.extend_from_slice(s);
    v
}

/// strptime's part that dates are written with; what is not said stays as it is in `c`. None: it does not fit.
fn by_form(s: &[u8], f: &[u8], c: &mut Civil) -> Option<Option<i64>> {
    let (mut i, mut j) = (0, 0);
    let mut unix = None;
    let mut half = None;
    let num = |s: &[u8], i: &mut usize, most: usize| -> Option<i64> {
        while s.get(*i) == Some(&b' ') {
            *i += 1;
        }
        let n = s[*i..].iter().take(most).take_while(|c| c.is_ascii_digit()).count();
        let v = std::str::from_utf8(&s[*i..*i + n]).ok()?.parse().ok();
        *i += n;
        v
    };
    while j < f.len() {
        if f[j] == b' ' {
            while s.get(i) == Some(&b' ') {
                i += 1;
            }
            j += 1;
            continue;
        }
        if f[j] != b'%' || j + 1 >= f.len() {
            if s.get(i) != Some(&f[j]) {
                return None;
            }
            i += 1;
            j += 1;
            continue;
        }
        let k = f[j + 1];
        j += 2;
        let word = |list: &[&str], i: &mut usize| -> Option<usize> {
            let r = String::from_utf8_lossy(&s[*i..]).to_lowercase();
            let k = list.iter().position(|m| r.starts_with(&m.to_lowercase()[..3]))?;
            *i += if r.starts_with(&list[k].to_lowercase()) { list[k].len() } else { 3 };
            Some(k)
        };
        match k {
            b'Y' => c.year = num(s, &mut i, 4)?,
            b'y' => {
                let y = num(s, &mut i, 2)?;
                c.year = y + if y >= 69 { 1900 } else { 2000 };
            }
            b'm' => c.month = num(s, &mut i, 2)? as u32,
            b'd' | b'e' => c.day = num(s, &mut i, 2)? as u32,
            b'H' | b'k' => c.hour = num(s, &mut i, 2)? as u32,
            b'I' | b'l' => c.hour = num(s, &mut i, 2)? as u32,
            b'M' => c.min = num(s, &mut i, 2)? as u32,
            b'S' => c.sec = num(s, &mut i, 2)? as u32,
            b's' => unix = Some(num(s, &mut i, 18)?),
            b'p' => {
                let r = s.get(i..i + 2)?.to_ascii_lowercase();
                half = Some(match &r[..] {
                    b"am" => false,
                    b"pm" => true,
                    _ => return None,
                });
                i += 2;
            }
            b'a' | b'A' => {
                word(&time::DAYS, &mut i)?;
            }
            b'b' | b'B' | b'h' => c.month = word(&time::MONTHS, &mut i)? as u32 + 1,
            b'T' | b'F' | b'R' | b'D' => {
                let whole: &[u8] = match k {
                    b'T' => b"%H:%M:%S",
                    b'F' => b"%Y-%m-%d",
                    b'R' => b"%H:%M",
                    _ => b"%m/%d/%y",
                };
                // read by itself, up to where it ends
                let n = (1..=s.len() - i).rev().find(|n| by_form(&s[i..i + n], whole, &mut c.clone()).is_some())?;
                by_form(&s[i..i + n], whole, c)?;
                i += n;
            }
            b'Z' => i += s[i..].iter().take_while(|c| c.is_ascii_alphabetic()).count(),
            b'%' => {
                if s.get(i) != Some(&b'%') {
                    return None;
                }
                i += 1;
            }
            _ => return None,
        }
    }
    if let Some(pm) = half {
        c.hour = c.hour % 12 + if pm { 12 } else { 0 };
    }
    (i == s.len()).then_some(unix)
}

pub fn date(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("date=", 'd'), ("set=", 's'), ("reference=", 'r'), ("utc", 'u'), ("universal", 'u'), ("rfc-email", 'R'), ("rfc-2822", 'R'), ("iso-8601?", 'I')];
    let p = options("date", args, &Spec { short: "d:s:D:r:uRI::", long, first: false })?;
    let clock = if p.has('u') { Clock::Utc } else { Clock::here() };
    let mut form: Option<&[u8]> = None;
    let mut set = p.value('s').map(<[u8]>::to_vec);
    for a in &p.rest {
        match bytes(a).strip_prefix(b"+") {
            Some(f) if form.is_none() => form = Some(f),
            // the old way to set it: MMDDhhmm[[CC]YY][.ss]
            None if set.is_none() && p.rest.len() < 3 => set = Some(old_way(bytes(a)).ok_or_else(|| wrong_date(bytes(a)))?),
            _ => return Err(usage("date", "a form is one word that begins with +", "รูปแบบเป็นคำเดียวที่ขึ้นต้นด้วย +")),
        }
    }
    let now = time::now();
    let read = |s: &[u8]| -> Option<(i64, u32)> {
        if let Some(f) = p.value('D') {
            let mut c = clock.civil(now.0);
            (c.hour, c.min, c.sec) = (0, 0, 0);
            if let Some(unix) = by_form(s, f, &mut c) {
                return match unix {
                    Some(u) => Some((u, 0)),
                    None => c.real().then(|| (clock.moment(&c), 0)),
                };
            }
        }
        time::read(s, &clock, now)
    };
    let (at, nsec) = if let Some(s) = &set {
        let t = read(s).ok_or_else(|| wrong_date(s))?;
        if let Err(e) = procs::set_clock(t.0, t.1) {
            say("date", &format!("the clock could not be set: {}", why(&e)));
            return Ok(1);
        }
        t
    } else if let Some(s) = p.value('d') {
        read(s).ok_or_else(|| wrong_date(s))?
    } else if let Some(f) = p.value('r') {
        let st = Dir::HERE.stat(&os(f), true).map_err(|e| {
            say_of("date", f, &e);
            1
        })?;
        (st.mtime.sec, st.mtime.nsec as u32)
    } else {
        now
    };
    let f: &[u8] = match (form, p.last_of("RI")) {
        (Some(f), _) => f,
        (None, Some('R')) => b"%a, %d %b %Y %H:%M:%S %z",
        (None, Some(_)) => match p.value('I').unwrap_or_default() {
            b"" | b"date" => b"%Y-%m-%d",
            b"h" | b"hours" => b"%Y-%m-%dT%H%z",
            b"m" | b"minutes" => b"%Y-%m-%dT%H:%M%z",
            b"s" | b"seconds" => b"%Y-%m-%dT%H:%M:%S%z",
            b"ns" => b"%Y-%m-%dT%H:%M:%S,%N%z",
            v => return Err(usage("date", &format!("-I takes date, hours, minutes, seconds or ns, not '{}'", shown(v)), "-I ใช้กับ date hours minutes seconds ns")),
        },
        _ => b"%a %b %e %H:%M:%S %Z %Y",
    };
    let mut l = time::format(f, at, nsec, &clock);
    if form.is_none() && p.last_of("RI") == Some('I') && l.contains(&b'T') {
        // +07:00, as ISO 8601 has it with a time that has its own :
        let n = l.len() - 2;
        l.insert(n, b':');
    }
    Ok(text("date", &l))
}

fn wrong_date(s: &[u8]) -> i32 {
    say("date", &format!("not a date: '{}'", shown(s)));
    1
}

/// `MMDDhhmm[[CC]YY][.ss]` as `[[CC]YY]MMDDhhmm[.ss]`.
fn old_way(s: &[u8]) -> Option<Vec<u8>> {
    let n = s.iter().take_while(|c| c.is_ascii_digit()).count();
    if !matches!(n, 8 | 10 | 12) {
        return None;
    }
    Some([&s[8..n], &s[..8], &s[n..]].concat())
}

/// `1.5`, `2m`, `1h`, `3d`, `infinity`.
fn span(s: &[u8]) -> Option<f64> {
    if matches!(s, b"inf" | b"infinity") {
        return Some(f64::INFINITY);
    }
    let (n, by) = match s.last()? {
        b's' => (&s[..s.len() - 1], 1.0),
        b'm' => (&s[..s.len() - 1], 60.0),
        b'h' => (&s[..s.len() - 1], 3600.0),
        b'd' => (&s[..s.len() - 1], 86_400.0),
        _ => (s, 1.0),
    };
    if n.is_empty() || !n.iter().all(|c| c.is_ascii_digit() || *c == b'.') {
        return None;
    }
    std::str::from_utf8(n).ok()?.parse::<f64>().ok().map(|v| v * by)
}

fn wait(secs: f64) {
    let secs = secs.min(1e9);
    std::thread::sleep(std::time::Duration::from_secs_f64(secs));
}

pub fn sleep(args: &[OsString]) -> Result<i32, i32> {
    // -1 is a wrong time, not an option
    if let Some(a) = args.first().filter(|a| bytes(a).starts_with(b"-") && bytes(a).get(1).is_some_and(u8::is_ascii_digit)) {
        return Err(usage("sleep", &format!("not a time: '{}'", shown(bytes(a))), "เวลาไม่ถูกต้อง"));
    }
    let p = options("sleep", args, &PLAIN)?;
    if p.rest.is_empty() {
        return Err(missing("sleep"));
    }
    let mut all = 0.0;
    for a in &p.rest {
        let Some(s) = span(bytes(a)) else {
            say("sleep", &format!("not a time: '{}' (5, 0.5, 2m, 1h, 1d)", shown(bytes(a))));
            return Ok(1);
        };
        all += s;
    }
    if all.is_infinite() {
        loop {
            wait(1e9);
        }
    }
    wait(all);
    Ok(0)
}

pub fn usleep(args: &[OsString]) -> Result<i32, i32> {
    let p = options("usleep", args, &PLAIN)?;
    let n = p.rest.first().map(|a| std::str::from_utf8(bytes(a)).ok().and_then(|a| a.parse::<u64>().ok()));
    match n {
        Some(Some(n)) => wait(n as f64 / 1e6),
        Some(None) => {
            say("usleep", "not a number");
            return Ok(1);
        }
        None => return Err(missing("usleep")),
    }
    Ok(0)
}

pub fn timeout(args: &[OsString]) -> Result<i32, i32> {
    let p = options("timeout", args, &Spec { short: "s:k:fp", long: &[("signal=", 's'), ("kill-after=", 'k'), ("foreground", 'f'), ("preserve-status", 'p')], first: true })?;
    if p.rest.len() < 2 {
        return Err(missing("timeout"));
    }
    let time = |v: &[u8]| {
        span(v).ok_or_else(|| {
            say("timeout", &format!("not a time: '{}'", shown(v)));
            125
        })
    };
    let sig = match p.value('s') {
        None => 15,
        Some(s) => super::procs::signal(s).ok_or_else(|| {
            say("timeout", &format!("no such signal: '{}'", shown(s)));
            125
        })?,
    };
    let most = time(bytes(&p.rest[0]))?;
    let kill = p.value('k').map(time).transpose()?;
    // a group of its own, for all the command starts to be told together
    let group = !p.has('f') && procs::own_group().is_ok();
    phai_sys::signal::catch_term();
    let mut child = match Command::new(&p.rest[1]).args(&p.rest[2..]).spawn() {
        Ok(c) => c,
        Err(e) => {
            say_of("timeout", bytes(&p.rest[1]), &e);
            return Ok(if e.kind() == io::ErrorKind::NotFound { 127 } else { 126 });
        }
    };
    let pid = child.id() as i32;
    let (tell, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tell.send(child.wait());
    });
    let send = |s: i32| {
        let _ = procs::send(pid, s);
        if group {
            // not to ourselves
            procs::ignore(s);
            let _ = procs::send(0, s);
            if !matches!(s, 9 | 18) {
                let _ = procs::send(0, 18);
            }
        }
        if !matches!(s, 9 | 18) {
            let _ = procs::send(pid, 18);
        }
    };
    let from = std::time::Instant::now();
    // 0: for ever
    let mut end = if most == 0.0 { f64::INFINITY } else { most };
    let mut out = false;
    let mut passed = false;
    loop {
        // told to end: the command is told too, and waited for
        if phai_sys::signal::term_asked() && !passed {
            passed = true;
            send(15);
        }
        let left = end - from.elapsed().as_secs_f64();
        if left <= 0.0 {
            if out {
                // SIGKILL goes to the command alone: to the group it would end us before we could answer
                let _ = procs::send(pid, 9);
                end = f64::INFINITY;
            } else {
                out = true;
                if sig == 9 {
                    let _ = procs::send(pid, 9);
                } else {
                    send(sig);
                }
                end = kill.map_or(f64::INFINITY, |k| from.elapsed().as_secs_f64() + k);
            }
            continue;
        }
        match hear.recv_timeout(std::time::Duration::from_secs_f64(left.min(0.2))) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return Ok(125),
            Ok(Err(e)) => {
                say("timeout", &why(&e));
                return Ok(125);
            }
            Ok(Ok(s)) => {
                use std::os::unix::process::ExitStatusExt;
                let killed = s.signal().unwrap_or(0);
                if out && !p.has('p') && killed != 9 {
                    return Ok(124);
                }
                return Ok(s.code().unwrap_or(128 + killed));
            }
        }
    }
}

pub fn which(args: &[OsString]) -> Result<i32, i32> {
    let p = options("which", args, &Spec { short: "a", long: &[("all", 'a')], first: false })?;
    if p.rest.is_empty() {
        return Err(missing("which"));
    }
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/sbin:/usr/bin:/sbin:/bin".into());
    let runs = |f: &OsStr| Dir::HERE.stat(f, true).is_ok_and(|s| s.is_file()) && Dir::HERE.may(f, 1);
    let mut out = Out::new("which");
    let mut code = 0;
    for n in &p.rest {
        let mut found = false;
        if bytes(n).contains(&b'/') {
            found = runs(n);
            if found {
                out.line(bytes(n));
            }
        } else {
            for d in bytes(&path).split(|c| *c == b':') {
                let f = join(if d.is_empty() { b"." } else { d }, bytes(n));
                if runs(&os(&f)) {
                    out.line(&f);
                    found = true;
                    if !p.has('a') {
                        break;
                    }
                }
            }
        }
        if !found {
            code = 1;
        }
    }
    Ok(out.done(code))
}

pub fn nproc(args: &[OsString]) -> Result<i32, i32> {
    options("nproc", args, &Spec { short: "", long: &[("all", 'a')], first: false })?;
    Ok(text("nproc", std::thread::available_parallelism().map_or(1, usize::from).to_string().as_bytes()))
}

pub fn tty(args: &[OsString]) -> Result<i32, i32> {
    let p = options("tty", args, &Spec { short: "s", long: &[("silent", 's'), ("quiet", 's')], first: false })?;
    if !io::stdin().is_terminal() {
        if !p.has('s') {
            text("tty", b"not a tty");
        }
        return Ok(1);
    }
    if !p.has('s') {
        match Dir::HERE.read_link(OsStr::new("/proc/self/fd/0")) {
            Ok(n) => return Ok(text("tty", bytes(&n))),
            Err(e) => {
                say("tty", &why(&e));
                return Ok(1);
            }
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_by_a_form() {
        let f = |s: &str, f: &str| {
            let mut c = Civil::of(0);
            by_form(s.as_bytes(), f.as_bytes(), &mut c).map(|u| u.unwrap_or(c.wall()))
        };
        assert_eq!(f("2021-06-05 01:02:03", "%Y-%m-%d %H:%M:%S"), Some(1_622_854_923));
        assert_eq!(f("2021-06-05 01:02:03", "%F %T"), Some(1_622_854_923));
        assert_eq!(f("5 Jun 21 1:02 pm", "%d %b %y %I:%M %p"), Some(1_622_898_120));
        assert_eq!(f("@77", "@%s"), Some(77));
        for (s, w) in [("2021", "%Y-%m"), ("x", "%d"), ("5 ", "%d"), ("5", "%q"), ("", "%d")] {
            assert_eq!(f(s, w), None, "{s} {w}");
        }
    }

    #[test]
    fn spans() {
        assert_eq!((span(b"1.5"), span(b"2m"), span(b"1d")), (Some(1.5), Some(120.0), Some(86_400.0)));
        for b in [&b""[..], b"s", b"-1", b"1x", b"1e3", b".", b"1 "] {
            assert_eq!(span(b), None);
        }
    }
}
