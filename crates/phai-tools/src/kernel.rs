//! What the kernel is told and says: `sysctl`, `dmesg`, `logger`; and `flock`, `run-parts`.

use super::read::open;
use crate::time::{self, Clock};
use crate::util::*;
use phai_sys::at::Dir;
use phai_sys::procs;
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal, Read, Write};
use std::os::unix::net::UnixDatagram;
use std::process::Command;

const SYS: &str = "/proc/sys";

/// `net.ipv4.ip_forward` to its file: a . is a folder, and a / the . of a name in it (`net.ipv4.conf.eth0/1.forwarding`);
/// with a / first, the other way round. Never out of /proc/sys.
fn key_path(k: &str) -> Option<String> {
    let slash = k.find(['/', '.']).is_some_and(|i| k.as_bytes()[i] == b'/');
    let p: String = if slash { k.into() } else { k.chars().map(|c| match c { '.' => '/', '/' => '.', c => c }).collect() };
    let p = p.trim_matches('/');
    (!p.is_empty() && !p.contains('\0') && p.split('/').all(|x| !matches!(x, "" | "." | ".."))).then(|| format!("{SYS}/{p}"))
}

/// The key as it is said, whichever way it was given: `kernel.ostype`.
fn dotted(k: &str) -> String {
    if k.find(['/', '.']).is_some_and(|i| k.as_bytes()[i] == b'/') {
        k.trim_matches('/').chars().map(|c| match c { '.' => '/', '/' => '.', c => c }).collect()
    } else {
        k.into()
    }
}

struct Sysctl {
    out: Out,
    code: i32,
    /// -e: a key not known is not said
    quiet_unknown: bool,
    values: bool,
    quiet: bool,
}

impl Sysctl {
    fn fail(&mut self, k: &str, e: &io::Error, soft: bool) {
        let gone = e.kind() == io::ErrorKind::NotFound;
        if soft {
            return;
        }
        // scripts ask so whether there is such a key: -e only keeps it from being said
        self.code = 1;
        if gone && self.quiet_unknown {
            return;
        }
        self.out.flush();
        say("sysctl", &format!("{k}: {}", if gone { "no such key".into() } else { why(e) }));
    }

    fn show(&mut self, k: &str, all: bool) {
        let Some(p) = key_path(k) else { return self.fail(k, &io::Error::from_raw_os_error(2), false) };
        let r = if Dir::HERE.stat(&os(p.as_bytes()), true).is_ok_and(|s| s.is_dir()) { Err(io::Error::from_raw_os_error(21)) } else { std::fs::read(&p) };
        match r {
            Ok(v) => {
                let v = v.strip_suffix(b"\n").unwrap_or(&v);
                let k = &dotted(k);
                for l in v.split(|c| *c == b'\n') {
                    if self.values {
                        self.out.line(l);
                    } else {
                        self.out.line(&[k.as_bytes(), b" = ", l].concat());
                    }
                }
            }
            // some may only be written, some only be read by the program itself
            Err(_) if all => {}
            Err(e) => self.fail(k, &e, false),
        }
    }

    fn set(&mut self, k: &str, v: &[u8], soft: bool) {
        let Some(p) = key_path(k) else { return self.fail(k, &io::Error::from_raw_os_error(2), soft) };
        // the kernel takes a value in one write, and never a new file
        let r = std::fs::OpenOptions::new().write(true).open(&p).and_then(|mut f| {
            let n = f.write(&[v, b"\n"].concat())?;
            if n == 0 { Err(io::Error::from_raw_os_error(22)) } else { Ok(()) }
        });
        match r {
            Ok(()) if !self.quiet => {
                let k = &dotted(k);
                let l = if self.values { v.to_vec() } else { [k.as_bytes(), b" = ", v].concat() };
                self.out.line(&l);
            }
            Ok(()) => {}
            Err(e) => self.fail(k, &e, soft),
        }
    }

    fn word(&mut self, w: &[u8], write: bool) {
        let w = String::from_utf8_lossy(w).into_owned();
        match w.split_once('=') {
            Some((k, v)) => self.set(k.trim(), v.trim().as_bytes(), false),
            None if write => {
                self.out.flush();
                say("sysctl", &format!("'{w}' is not KEY=VALUE"));
                self.code = 1;
            }
            None => self.show(w.trim(), false),
        }
    }

    fn file(&mut self, f: &OsStr) {
        let mut t = Vec::new();
        if let Err(e) = open(f).and_then(|mut h| h.read_to_end(&mut t)) {
            say_of("sysctl", bytes(f), &e);
            self.code = 1;
            return;
        }
        for (i, l) in t.split(|c| *c == b'\n').enumerate() {
            let l = String::from_utf8_lossy(l);
            let l = l.trim();
            if l.is_empty() || l.starts_with(['#', ';']) {
                continue;
            }
            let Some((k, v)) = l.split_once('=') else {
                self.out.flush();
                say("sysctl", &format!("{}: line {} is not KEY = VALUE", shown(bytes(f)), i + 1));
                self.code = 1;
                continue;
            };
            // -key = value: tried, and nothing said when it cannot be
            let (soft, k) = k.trim().strip_prefix('-').map_or((false, k.trim()), |k| (true, k.trim()));
            let gone = self.quiet_unknown && key_path(k).is_none_or(|p| !std::path::Path::new(&p).exists());
            if !gone {
                self.set(k, v.trim().as_bytes(), soft);
            }
        }
    }
}

pub fn sysctl(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("all", 'a'), ("load?", 'p'), ("values", 'n'), ("quiet", 'q'), ("ignore", 'e'), ("write", 'w')];
    let p = options("sysctl", args, &Spec { short: "apnqew", long, first: false })?;
    let mut s = Sysctl { out: Out::new("sysctl"), code: 0, quiet_unknown: p.has('e'), values: p.has('n'), quiet: p.has('q') };
    if p.has('p') {
        let mut f = p.rest.clone();
        f.extend(p.value('p').filter(|v| !v.is_empty()).map(os));
        if f.is_empty() {
            f.push("/etc/sysctl.conf".into());
        }
        f.iter().for_each(|f| s.file(f));
    } else if p.has('a') {
        // every file under /proc/sys, folder by folder, by name
        let mut todo = vec![(String::new(), String::new())];
        while let Some((dir, key)) = todo.pop() {
            let mut l: Vec<(String, bool)> = std::fs::read_dir(format!("{SYS}/{dir}"))
                .into_iter()
                .flatten()
                .filter_map(|e| {
                    let e = e.ok()?;
                    Some((e.file_name().to_str()?.to_string(), e.file_type().ok()?.is_dir()))
                })
                .collect();
            l.sort_unstable();
            let name = |n: &str| if key.is_empty() { n.replace('.', "/") } else { format!("{key}.{}", n.replace('.', "/")) };
            let path = |n: &str| if dir.is_empty() { n.to_string() } else { format!("{dir}/{n}") };
            l.iter().filter(|x| !x.1).for_each(|(n, _)| s.show(&name(n), true));
            todo.extend(l.iter().rev().filter(|x| x.1).map(|(n, _)| (path(n), name(n))));
        }
    } else if p.rest.is_empty() {
        return Err(missing("sysctl"));
    } else {
        p.rest.iter().for_each(|a| s.word(bytes(a), p.has('w')));
    }
    Ok(s.out.done(s.code))
}

pub fn dmesg(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("read-clear", 'c'), ("clear", 'C'), ("raw", 'r'), ("console-level=", 'n'), ("console-off", 'D'), ("console-on", 'E')];
    let p = options("dmesg", args, &Spec { short: "cCrn:s:DE", long, first: false })?;
    let trouble = |e: io::Error| {
        say("dmesg", &why(&e));
        1
    };
    if let Some(n) = p.value('n') {
        let n = std::str::from_utf8(n).ok().and_then(|n| n.parse::<i32>().ok()).filter(|n| (1..=8).contains(n)).ok_or_else(|| {
            say("dmesg", "a level is 1 to 8");
            1
        })?;
        return procs::kernel_log(8, n).map_err(trouble).map(|()| 0);
    }
    for (c, what) in [('C', 5), ('D', 6), ('E', 7)] {
        if p.has(c) {
            return procs::kernel_log(what, 0).map_err(trouble).map(|()| 0);
        }
    }
    let b = procs::kernel_said(p.has('c')).map_err(trouble)?;
    let mut out = Out::new("dmesg");
    // to a terminal only what is letters: a name some device gave itself could else drive it
    let safe = io::stdout().is_terminal();
    let b = b.strip_suffix(b"\n").unwrap_or(&b);
    for l in b.split(|c| *c == b'\n').filter(|_| !b.is_empty()) {
        // <6> before each line: how much it matters
        let at = l.iter().position(|c| *c == b'>').filter(|i| !p.has('r') && *i < 6 && l[0] == b'<' && l[1..*i].iter().all(u8::is_ascii_digit)).map_or(0, |i| i + 1);
        out.line(&if safe { plain(&l[at..]) } else { l[at..].to_vec() });
    }
    Ok(out.done(0))
}

const PLACES: [(&str, i32); 21] = [
    ("kern", 0), ("user", 1), ("mail", 2), ("daemon", 3), ("auth", 4), ("security", 4), ("syslog", 5), ("lpr", 6), ("news", 7), ("uucp", 8), ("cron", 9), ("authpriv", 10),
    ("ftp", 11), ("local0", 16), ("local1", 17), ("local2", 18), ("local3", 19), ("local4", 20), ("local5", 21), ("local6", 22), ("local7", 23),
];
const LEVELS: [(&str, i32); 11] = [("emerg", 0), ("panic", 0), ("alert", 1), ("crit", 2), ("err", 3), ("error", 3), ("warning", 4), ("warn", 4), ("notice", 5), ("info", 6), ("debug", 7)];

/// `daemon.err`, `err`, `27`.
fn priority(s: &str) -> Option<i32> {
    if let Ok(n) = s.parse::<i32>() {
        return (0..=191).contains(&n).then_some(n);
    }
    let (f, l) = s.split_once('.').unwrap_or(("user", s));
    let of = |l: &[(&str, i32)], w: &str| l.iter().find(|x| x.0 == w).map(|x| x.1);
    Some(of(&PLACES, f)? << 3 | of(&LEVELS, l)?)
}

pub fn logger(args: &[OsString]) -> Result<i32, i32> {
    let p = options("logger", args, &Spec { short: "st:p:i", long: &[("stderr", 's'), ("tag=", 't'), ("priority=", 'p'), ("id", 'i')], first: true })?;
    let pri = match p.value('p') {
        None => 13,
        Some(v) => priority(&String::from_utf8_lossy(v)).ok_or_else(|| {
            say("logger", &format!("not known: '{}' (as daemon.err, user.notice)", shown(v)));
            1
        })?,
    };
    let tag = p.value('t').map_or_else(|| crate::names::Names::read().person_or_number(procs::who().0), <[u8]>::to_vec);
    let id = if p.has('i') { format!("[{}]", std::process::id()) } else { String::new() };
    let to = UnixDatagram::unbound().and_then(|s| s.connect("/dev/log").map(|()| s));
    let clock = Clock::here();
    let mut code = 0;
    let mut one = |l: &[u8]| {
        // a line of its own for each: nobody writes a second entry inside the first
        for l in l.split(|c| *c == b'\n').filter(|l| !l.is_empty()) {
            let said: Vec<u8> = [&tag[..], id.as_bytes(), b": ", &l[..l.len().min(8000)]].concat();
            if p.has('s') {
                let _ = io::stderr().write_all(&[&said[..], b"\n"].concat());
            }
            let m = [format!("<{pri}>").as_bytes(), &time::format(b"%b %e %H:%M:%S ", time::now().0, 0, &clock), &said].concat();
            if let Ok(s) = &to {
                if let Err(e) = s.send(&m) {
                    say("logger", &why(&e));
                    code = 1;
                }
            }
        }
    };
    if p.rest.is_empty() {
        let mut l = super::text::Lines::new(stdin_raw(), b'\n');
        let mut b = Vec::new();
        while l.next(&mut b).map_err(|e| {
            say("logger", &why(&e));
            1
        })? {
            one(&b);
        }
    } else {
        one(&p.rest.iter().map(|r| bytes(r)).collect::<Vec<_>>().join(&b' '));
    }
    if let Err(e) = to {
        say("logger", &format!("nobody listens on /dev/log: {}", why(&e)));
        code = 1;
    }
    Ok(code)
}

pub fn flock(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("shared", 's'), ("exclusive", 'x'), ("unlock", 'u'), ("nonblock", 'n'), ("nb", 'n'), ("command=", 'c')];
    let p = options("flock", args, &Spec { short: "sxuen", long, first: true })?;
    let Some(on) = p.rest.first() else { return Err(missing("flock")) };
    let how = match p.last_of("sxeu") {
        Some('s') => 1,
        Some('u') => 8,
        _ => 2,
    } | if p.has('n') { 4 } else { 0 };
    let mut run: Vec<OsString> = p.rest[1..].to_vec();
    // before FILE or after it
    let line = if let Some(c) = p.value('c') {
        if !run.is_empty() {
            return Err(usage("flock", "--command and a command after FILE", "บอกคำสั่งไว้สองที่"));
        }
        Some(os(c))
    } else if run.first().is_some_and(|a| a == "-c" || a == "--command") {
        let [_, c] = &run[..] else { return Err(usage("flock", "-c takes one command line", "-c รับคำสั่งบรรทัดเดียว")) };
        Some(c.clone())
    } else {
        None
    };
    if let Some(c) = line {
        run = vec!["/bin/sh".into(), "-c".into(), c];
    }
    let number = std::str::from_utf8(bytes(on)).ok().and_then(|n| n.parse::<i32>().ok()).filter(|_| run.is_empty());
    let taken = |r: io::Result<()>| match r {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(11) => Err(1),
        Err(e) => {
            say_of("flock", bytes(on), &e);
            Err(1)
        }
    };
    if run.is_empty() {
        // the shell's own descriptor: the lock stays with it when we have ended
        let Some(n) = number else { return Err(usage("flock", "a command to run, or a descriptor's number", "ต้องมีคำสั่ง หรือเลขช่องไฟล์ของเชลล์")) };
        return taken(procs::lock(n, how)).map(|()| 0);
    }
    let f = std::fs::OpenOptions::new().read(true).append(true).create(true).open(on).or_else(|_| std::fs::File::open(on)).map_err(|e| {
        say_of("flock", bytes(on), &e);
        1
    })?;
    use std::os::fd::AsRawFd;
    taken(procs::lock(f.as_raw_fd(), how))?;
    match Command::new(&run[0]).args(&run[1..]).status() {
        Ok(s) => {
            use std::os::unix::process::ExitStatusExt;
            Ok(s.code().unwrap_or(128 + s.signal().unwrap_or(0)))
        }
        Err(e) => {
            say_of("flock", bytes(&run[0]), &e);
            Ok(if e.kind() == io::ErrorKind::NotFound { 127 } else { 126 })
        }
    }
}

pub fn run_parts(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("arg=", 'a'), ("umask=", 'u'), ("reverse", 'r'), ("test", 't'), ("exit-on-error", 'e'), ("list", 'l')];
    let p = options("run-parts", args, &Spec { short: "a:u:t", long, first: false })?;
    let [dir] = &p.rest[..] else { return Err(if p.rest.is_empty() { missing("run-parts") } else { usage("run-parts", "one folder only", "บอกโฟลเดอร์ได้อันเดียว") }) };
    if let Some(u) = p.value('u') {
        let m = std::str::from_utf8(u).ok().and_then(|u| u32::from_str_radix(u, 8).ok()).filter(|m| *m <= 0o777).ok_or_else(|| {
            say("run-parts", &format!("not a umask: '{}'", shown(u)));
            1
        })?;
        phai_sys::at::set_umask(m);
    }
    let mut l: Vec<Vec<u8>> = std::fs::read_dir(dir)
        .map_err(|e| {
            say_of("run-parts", bytes(dir), &e);
            1
        })?
        .filter_map(|e| Some(bytes(&e.ok()?.file_name()).to_vec()))
        // never what an editor or a package left there: letters, digits, - _ and . only
        .filter(|n| n.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')) && n[0] != b'.')
        .collect();
    l.sort_unstable();
    if p.has('r') {
        l.reverse();
    }
    let with: Vec<OsString> = p.opts.iter().filter(|o| o.0 == 'a').map(|o| os(&o.1)).collect();
    let mut out = Out::new("run-parts");
    let mut code = 0;
    for n in l {
        let f = os(&join(bytes(dir), &n));
        if !Dir::HERE.stat(&f, true).is_ok_and(|s| s.is_file()) || !p.has('l') && !Dir::HERE.may(&f, 1) {
            continue;
        }
        if p.has('t') || p.has('l') {
            out.line(bytes(&f));
            continue;
        }
        let r = Command::new(&f).args(&with).status();
        let bad = match r {
            Ok(s) if s.success() => None,
            Ok(s) => Some(s.code().map_or_else(|| "stopped by a signal".into(), |c| format!("ended with {c}"))),
            Err(e) => Some(why(&e)),
        };
        if let Some(b) = bad {
            say("run-parts", &format!("{}: {b}", shown(bytes(&f))));
            code = 1;
            if p.has('e') {
                break;
            }
        }
    }
    Ok(out.done(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_stay_in_proc_sys() {
        let k = |s: &str| key_path(s);
        assert_eq!(k("kernel.hostname").as_deref(), Some("/proc/sys/kernel/hostname"));
        assert_eq!(k("net.ipv4.conf.eth0/1.forwarding").as_deref(), Some("/proc/sys/net/ipv4/conf/eth0.1/forwarding"));
        assert_eq!(k("net/ipv4/conf/eth0.1/forwarding").as_deref(), Some("/proc/sys/net/ipv4/conf/eth0.1/forwarding"));
        for b in ["", ".", "/", "..", "kernel//x", "../../etc/passwd", "kernel/../../../etc/passwd", "a...b", "a\0"] {
            assert_eq!(k(b), None, "{b}");
        }
        assert_eq!([priority("daemon.err"), priority("err"), priority("27"), priority("local7.debug")], [Some(27), Some(11), Some(27), Some(191)]);
        assert_eq!([priority("x.err"), priority("daemon"), priority("192"), priority("-1"), priority("")], [None; 5]);
    }
}
