//! Processes, read from /proc (proc(5)): `ps`, `pidof`, `pgrep`, `pkill`, `kill`, `killall`; how one is started: `nohup`,
//! `setsid`, `nice`, `renice`, `time`; how the machine does: `uptime`, `free`.

use super::who::become_it;
use crate::names::Names;
use crate::regex::{How, Regex};
use crate::time::{self, Clock};
use crate::util::*;
use phai_sys::procs;
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

/// Linux's signals on x86-64 and ARM64, from 1 on.
const SIGNALS: [&str; 31] = [
    "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "BUS", "FPE", "KILL", "USR1", "SEGV", "USR2", "PIPE", "ALRM", "TERM", "STKFLT", "CHLD", "CONT", "STOP",
    "TSTP", "TTIN", "TTOU", "URG", "XCPU", "XFSZ", "VTALRM", "PROF", "WINCH", "POLL", "PWR", "SYS",
];
const REAL_TIME: (i32, i32) = (35, 64);

/// `9`, `KILL`, `SIGKILL`, `kill`, `RTMIN+2`, `0` (or `EXIT`: only asks if it is there).
pub fn signal(s: &[u8]) -> Option<i32> {
    let t = std::str::from_utf8(s).ok()?.to_ascii_uppercase();
    if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) {
        return t.parse().ok().filter(|n| (0..=64).contains(n));
    }
    let t = t.strip_prefix("SIG").unwrap_or(&t);
    if let Some(i) = SIGNALS.iter().position(|n| *n == t) {
        return Some(i as i32 + 1);
    }
    let real = |r: &str, from: i32| if r.is_empty() { Some(from) } else { r.parse::<i32>().ok().map(|n| from + n) };
    let n = match t {
        "EXIT" => return Some(0),
        "IOT" => return Some(6),
        "CLD" => return Some(17),
        "IO" => return Some(29),
        _ if t.starts_with("RTMIN") => real(&t[5..], REAL_TIME.0)?,
        _ if t.starts_with("RTMAX") => real(&t[5..], REAL_TIME.1)?,
        _ => return None,
    };
    (REAL_TIME.0..=REAL_TIME.1).contains(&n).then_some(n)
}

fn signal_name(n: i32) -> String {
    match n {
        1..=31 => SIGNALS[n as usize - 1].into(),
        35 => "RTMIN".into(),
        64 => "RTMAX".into(),
        36..=63 => format!("RTMIN+{}", n - 35),
        _ => n.to_string(),
    }
}

/// `kill -l`: all of them, or each one asked: a number's name, a name's number, the name behind a shell's code (128 and up).
fn list(cmd: &'static str, args: &[OsString]) -> i32 {
    let mut out = Out::new(cmd);
    if args.is_empty() {
        for n in (1..=31).chain([35, 64]) {
            out.line(format!("{n:>2}) {}", signal_name(n)).as_bytes());
        }
    }
    let mut code = 0;
    for a in args {
        let b = bytes(a);
        let number = std::str::from_utf8(b).ok().and_then(|s| s.parse::<i32>().ok());
        match (number, signal(b)) {
            (Some(n), _) if n > 128 && n - 128 <= 64 => out.line(signal_name(n - 128).as_bytes()),
            (Some(_), Some(n)) => out.line(signal_name(n).as_bytes()),
            (None, Some(n)) => out.line(n.to_string().as_bytes()),
            _ => {
                out.flush();
                say(cmd, &format!("no such signal: '{}'", shown(b)));
                code = 1;
            }
        }
    }
    out.done(code)
}

fn bad_signal(cmd: &str, s: &[u8]) -> i32 {
    say(cmd, &format!("no such signal: '{}' ({cmd} -l lists them)", shown(s)));
    1
}

/// Whether help is all that is asked: then it is shown.
fn helped(cmd: &str, args: &[OsString]) -> bool {
    let is = args.first().is_some_and(|a| a == "--help" || a == "--th") && args.iter().all(|a| a == "--help" || a == "--th");
    if is {
        let _ = options(cmd, args, &Spec { short: "", long: &[], first: false });
    }
    is
}

/// `-9`, `-KILL`, `-SIGKILL`, `-s KILL` before the rest; what is left after them. Err: the code to end with.
fn which_signal<'a>(cmd: &'static str, args: &'a [OsString]) -> Result<(i32, &'a [OsString]), i32> {
    let Some(a) = args.first().map(|a| bytes(a)) else { return Ok((15, args)) };
    if a == b"-s" {
        let Some(s) = args.get(1) else { return Err(usage(cmd, "option '-s' needs a value", "ตัวเลือก '-s' ต้องมีค่าตามหลัง")) };
        return Ok((signal(bytes(s)).ok_or_else(|| bad_signal(cmd, bytes(s)))?, &args[2..]));
    }
    if let Some(s) = a.strip_prefix(b"-").filter(|s| !s.is_empty() && *s != b"-") {
        if s[0].is_ascii_digit() || s[0].is_ascii_uppercase() || signal(s).is_some() {
            return Ok((signal(s).ok_or_else(|| bad_signal(cmd, s))?, &args[1..]));
        }
    }
    Ok((15, args))
}

pub fn kill(args: &[OsString]) -> Result<i32, i32> {
    if helped("kill", args) {
        return Ok(0);
    }
    if args.first().is_some_and(|a| a == "-l" || a == "-L") {
        return Ok(list("kill", &args[1..]));
    }
    let (sig, mut rest) = which_signal("kill", args)?;
    // a group (-123) only after a signal or --: alone it would be a signal
    if rest.first().is_some_and(|a| a == "--") {
        rest = &rest[1..];
    } else if rest.len() == args.len() && rest.first().is_some_and(|a| bytes(a).starts_with(b"-")) {
        let o = shown(bytes(&rest[0]));
        return Err(usage("kill", &format!("unknown option '{o}'"), &format!("ไม่รู้จักตัวเลือก '{o}'")));
    }
    if rest.is_empty() {
        return Err(missing("kill"));
    }
    let mut code = 0;
    for a in rest {
        let Some(pid) = std::str::from_utf8(bytes(a)).ok().and_then(|s| s.parse::<i32>().ok()).filter(|n| *n != i32::MIN) else {
            say("kill", &format!("not a process's number: '{}'", shown(bytes(a))));
            code = 1;
            continue;
        };
        if let Err(e) = procs::send(pid, sig) {
            say("kill", &format!("{pid}: {}", if e.raw_os_error() == Some(3) { "no such process".into() } else { why(&e) }));
            code = 1;
        }
    }
    Ok(code)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub pid: i32,
    pub comm: Vec<u8>,
    pub state: u8,
    pub ppid: i32,
    pub group: i32,
    pub session: i32,
    pub tty: i64,
    /// Of the processor, in hundredths of a second.
    pub used: u64,
    pub nice: i64,
    /// Started so many hundredths after the machine did.
    pub start: u64,
    pub size: u64,
    /// In pages.
    pub held: u64,
    /// Real and in effect.
    pub uid: (u32, u32),
    pub gid: (u32, u32),
    /// Its words, each ended by NUL; empty for the kernel's own.
    pub args: Vec<u8>,
}

impl Proc {
    /// /proc/N/stat: the name stands in ( ) and may hold anything, a ) too, so it ends at the last one.
    fn parse(b: &[u8]) -> Option<Proc> {
        let (i, j) = (b.iter().position(|c| *c == b'(')?, b.iter().rposition(|c| *c == b')')?);
        let f: Vec<&str> = std::str::from_utf8(b.get(j + 1..)?).ok()?.split_ascii_whitespace().collect();
        let n = |i: usize| f.get(i).and_then(|v| v.parse::<i64>().ok());
        Some(Proc {
            pid: std::str::from_utf8(&b[..i]).ok()?.trim().parse().ok()?,
            comm: b.get(i + 1..j)?.to_vec(),
            state: *f.first()?.as_bytes().first()?,
            ppid: n(1)? as i32,
            group: n(2)? as i32,
            session: n(3)? as i32,
            tty: n(4)?,
            used: (n(11)?.max(0) + n(12)?.max(0)) as u64,
            nice: n(16)?,
            start: f.get(19)?.parse().ok()?,
            size: f.get(20)?.parse().ok()?,
            held: n(21)?.max(0) as u64,
            ..Proc::default()
        })
    }

    /// One that has gone since is None.
    pub fn read(dir: &str) -> Option<Proc> {
        let mut p = Proc::parse(&std::fs::read(format!("{dir}/stat")).ok()?)?;
        let st = std::fs::read(format!("{dir}/status")).ok()?;
        let two = |name: &[u8]| -> Option<(u32, u32)> {
            let l = st.split(|c| *c == b'\n').find_map(|l| l.strip_prefix(name))?;
            let mut n = std::str::from_utf8(l).ok()?.split_ascii_whitespace().map(|v| v.parse().ok());
            Some((n.next()??, n.next()??))
        };
        p.uid = two(b"Uid:")?;
        p.gid = two(b"Gid:")?;
        p.args = std::fs::read(format!("{dir}/cmdline")).unwrap_or_default();
        Some(p)
    }

    /// Its words as a line; `None` when it has none (the kernel's own, one that has ended).
    fn line(&self) -> Option<Vec<u8>> {
        let end = self.args.iter().rposition(|c| *c != 0)? + 1;
        Some(self.args[..end].iter().map(|c| if *c == 0 { b' ' } else if *c < b' ' || *c == 127 { b'?' } else { *c }).collect())
    }

    fn word(&self, i: usize) -> &[u8] {
        self.args.split(|c| *c == 0).nth(i).unwrap_or_default()
    }

    /// Called so: its name, or, as the kernel keeps 15 letters of it only, what it was started as; with a / in it, the
    /// path it was started by or the file it is.
    fn called(&self, name: &[u8]) -> bool {
        if name.contains(&b'/') {
            return self.word(0) == name || std::fs::read_link(format!("/proc/{}/exe", self.pid)).is_ok_and(|p| bytes(p.as_os_str()) == name);
        }
        if self.comm == name {
            return true;
        }
        let long = self.comm.len() == 15 && name.starts_with(&self.comm);
        last_name(self.word(0)) == name && !self.args.is_empty() || long && last_name(self.word(1)) == name
    }

    /// Still the same one, not another that has its number now.
    fn still(&self) -> bool {
        std::fs::read(format!("/proc/{}/stat", self.pid)).ok().and_then(|b| Proc::parse(&b)).is_some_and(|p| p.start == self.start)
    }

    fn send(&self, sig: i32) -> io::Result<()> {
        if !self.still() {
            return Err(io::Error::from_raw_os_error(3));
        }
        procs::send(self.pid, sig)
    }
}

/// All there are, by number.
pub fn all(cmd: &str) -> Result<Vec<Proc>, i32> {
    let fail = |e: &io::Error| {
        say_of(cmd, b"/proc", e);
        1
    };
    let mut v: Vec<i32> = std::fs::read_dir("/proc").map_err(|e| fail(&e))?.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok()).collect();
    if v.is_empty() {
        say(cmd, "/proc is not mounted: no process can be seen");
        return Err(1);
    }
    v.sort_unstable();
    Ok(v.iter().filter_map(|p| Proc::read(&format!("/proc/{p}"))).collect())
}

pub fn pidof(args: &[OsString]) -> Result<i32, i32> {
    let p = options("pidof", args, &Spec { short: "so:", long: &[("single-shot", 's'), ("omit-pid=", 'o')], first: false })?;
    let mut omit = vec![std::process::id() as i32];
    for (_, v) in p.opts.iter().filter(|o| o.0 == 'o') {
        for w in v.split(|c| *c == b',') {
            omit.push(if w == b"%PPID" {
                std::os::unix::process::parent_id() as i32
            } else {
                std::str::from_utf8(w).ok().and_then(|w| w.parse().ok()).ok_or_else(|| {
                    say("pidof", &format!("not a process's number: '{}'", shown(w)));
                    1
                })?
            });
        }
    }
    let all = all("pidof")?;
    let mut found: Vec<Vec<u8>> = Vec::new();
    for n in &p.rest {
        // the newest first
        for x in all.iter().rev().filter(|x| !omit.contains(&x.pid) && x.called(bytes(n))) {
            found.push(x.pid.to_string().into_bytes());
            if p.has('s') {
                break;
            }
        }
        if p.has('s') && !found.is_empty() {
            break;
        }
    }
    if found.is_empty() {
        return Ok(1);
    }
    let mut out = Out::new("pidof");
    out.line(&found.join(&b' '));
    Ok(out.done(0))
}

pub fn killall(args: &[OsString]) -> Result<i32, i32> {
    if helped("killall", args) {
        return Ok(0);
    }
    if args.first().is_some_and(|a| a == "-l") {
        return Ok(list("killall", &args[1..]));
    }
    // -q before the signal or after it
    let quiet = args.iter().take_while(|a| bytes(a).starts_with(b"-")).any(|a| a == "-q");
    let args: Vec<OsString> = args.iter().enumerate().filter(|(i, a)| !(*a == "-q" && args[..*i].iter().all(|b| bytes(b).starts_with(b"-")))).map(|a| a.1.clone()).collect();
    let (sig, rest) = which_signal("killall", &args)?;
    let p = options("killall", rest, &Spec { short: "q", long: &[("quiet", 'q')], first: false })?;
    if p.rest.is_empty() {
        return Err(missing("killall"));
    }
    let me = std::process::id() as i32;
    let mut code = 0;
    let all = all("killall")?;
    for n in &p.rest {
        let mut any = false;
        for x in all.iter().filter(|x| x.pid != me && x.called(bytes(n))) {
            match x.send(sig) {
                Ok(()) => any = true,
                // gone by itself in between
                Err(e) if e.raw_os_error() == Some(3) => {}
                Err(e) => {
                    say("killall", &format!("{} ({}): {}", shown(bytes(n)), x.pid, why(&e)));
                    code = 1;
                    any = true;
                }
            }
        }
        if !any {
            code = 1;
            if !quiet && !p.has('q') {
                say("killall", &format!("{}: no such process", shown(bytes(n))));
            }
        }
    }
    Ok(code)
}

pub fn pgrep(args: &[OsString]) -> Result<i32, i32> {
    grep("pgrep", args)
}

pub fn pkill(args: &[OsString]) -> Result<i32, i32> {
    if args.first().is_some_and(|a| a == "-l") {
        return Ok(list("pkill", &args[1..]));
    }
    grep("pkill", args)
}

/// pgrep and pkill: the processes by a pattern and by whose they are.
fn grep(cmd: &'static str, args: &[OsString]) -> Result<i32, i32> {
    let kills = cmd == "pkill";
    let mut sig = 15;
    let mut left = args.to_vec();
    if kills {
        // -9, -HUP, -SIGHUP anywhere before the pattern
        if let Some(i) = left.iter().take_while(|a| *a != "--").position(|a| bytes(a).strip_prefix(b"-").is_some_and(|s| signal(s).is_some() || s.first().is_some_and(u8::is_ascii_uppercase) && s.len() > 2)) {
            let s = left.remove(i);
            let s = &bytes(&s)[1..];
            sig = signal(s).ok_or_else(|| bad_signal(cmd, s))?;
        }
    }
    let spec = if kills { Spec { short: "xfvnos:P:u:U:e", long: &[], first: false } } else { Spec { short: "flavnoxs:P:u:U:d:", long: &[], first: false } };
    let p = options(cmd, &left, &spec)?;
    let numbers = |c: char| -> Result<Option<Vec<i32>>, i32> {
        let Some(v) = p.value(c) else { return Ok(None) };
        let names = Names::read();
        let mut l = Vec::new();
        for w in v.split(|c| *c == b',') {
            let n = if matches!(c, 'u' | 'U') { names.uid(w).map(|u| u as i32) } else { std::str::from_utf8(w).ok().and_then(|w| w.parse().ok()) };
            l.push(n.ok_or_else(|| {
                say(cmd, &format!("-{c}: '{}' is not known", shown(w)));
                2
            })?);
        }
        Ok(Some(l))
    };
    let me = std::process::id() as i32;
    let (session, parent, euid, uid) = (numbers('s')?, numbers('P')?, numbers('u')?, numbers('U')?);
    let session = session.map(|v| v.into_iter().map(|s| if s == 0 { Proc::read("/proc/self").map_or(0, |p| p.session) } else { s }).collect::<Vec<_>>());
    if p.rest.len() > 1 {
        return Err(usage(cmd, "one pattern only", "บอกรูปแบบได้อันเดียว"));
    }
    if p.rest.is_empty() && session.is_none() && parent.is_none() && euid.is_none() && uid.is_none() {
        return Err(missing(cmd));
    }
    if p.has('n') && p.has('o') {
        return Err(usage(cmd, "-n and -o do not go together", "-n กับ -o ใช้พร้อมกันไม่ได้"));
    }
    let mut re = match p.rest.first() {
        None => None,
        Some(r) => Some(Regex::new(bytes(r), How { ere: true, whole: p.has('x'), ..How::default() }).map_err(|e| {
            say(cmd, &format!("'{}': {e}", shown(bytes(r))));
            2
        })?),
    };
    let is = |l: &Option<Vec<i32>>, v: i32| l.as_ref().is_none_or(|l| l.contains(&v));
    let mut found = Vec::new();
    for x in all(cmd)? {
        if x.pid == me {
            continue;
        }
        let mut yes = is(&session, x.session) && is(&parent, x.ppid) && is(&euid, x.uid.1 as i32) && is(&uid, x.uid.0 as i32);
        if let (true, Some(re)) = (yes, &mut re) {
            let what = if p.has('f') { x.line().unwrap_or_else(|| x.comm.clone()) } else { x.comm.clone() };
            yes = re.is_match(&what).map_err(|e| {
                say(cmd, &e.to_string());
                2
            })?;
        }
        if yes != p.has('v') {
            found.push(x);
        }
    }
    // the newest or the oldest alone
    let one = if p.has('n') { found.iter().max_by_key(|x| (x.start, x.pid)) } else { found.iter().min_by_key(|x| (x.start, x.pid)) }.cloned();
    if p.has('n') || p.has('o') {
        found = one.into_iter().collect();
    }
    let mut out = Out::new(cmd);
    let mut any = false;
    for x in &found {
        if kills {
            match x.send(sig) {
                Ok(()) => {
                    any = true;
                    if p.has('e') {
                        out.line(&[&x.comm[..], format!(" killed (pid {})", x.pid).as_bytes()].concat());
                    }
                }
                Err(e) if e.raw_os_error() == Some(3) => {}
                Err(e) => {
                    out.flush();
                    say(cmd, &format!("{} ({}): {}", shown(&x.comm), x.pid, why(&e)));
                }
            }
            continue;
        }
        any = true;
        let mut l = x.pid.to_string().into_bytes();
        if p.has('a') {
            l.push(b' ');
            l.extend(x.line().unwrap_or_else(|| x.comm.clone()));
        } else if p.has('l') {
            l.push(b' ');
            l.extend_from_slice(&x.comm);
        }
        out.line(&l);
    }
    Ok(out.done(i32::from(!any)))
}

/// Seconds since the machine started.
fn up() -> f64 {
    std::fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split(' ').next()?.parse().ok()).unwrap_or(0.0)
}

/// `0:05`, `59:59`, from a thousand minutes on `17h05`, from a hundred hours `4d06`.
fn minutes(secs: u64) -> String {
    let (m, h) = (secs / 60, secs / 3600);
    if m < 1000 {
        format!("{m}:{:02}", secs % 60)
    } else if h < 100 {
        format!("{h}h{:02}", m % 60)
    } else {
        format!("{}d{:02}", h / 24, h % 24)
    }
}

/// KiB in 4 columns: `1652`, `75m`, `2.1g`.
fn small(k: u64) -> String {
    match k {
        0..=9999 => k.to_string(),
        10_000..=1_048_575 => format!("{}m", k >> 10),
        _ if k < 100 << 20 => format!("{}.{}g", k >> 20, ((k & ((1 << 20) - 1)) * 10) >> 20),
        _ => format!("{}g", k >> 20),
    }
}

/// The terminal's name by its number, as the kernel numbers them (Documentation/admin-guide/devices.txt).
fn terminal(n: i64) -> String {
    let (major, minor) = ((n >> 8) & 0xfff, (n & 0xff) | ((n >> 12) & 0xf_ff00));
    match major {
        0 => "?".into(),
        4 if minor < 64 => format!("tty{minor}"),
        4 => format!("ttyS{}", minor - 64),
        5 if minor == 1 => "console".into(),
        136..=143 => format!("pts/{}", (major - 136) * 256 + minor),
        _ => format!("{major},{minor}"),
    }
}

/// `ps -o`'s columns: name, header, width, to the right.
const COLUMNS: [(&str, &str, usize, bool); 22] = [
    ("user", "USER", 8, false),
    ("group", "GROUP", 8, false),
    ("comm", "COMMAND", 16, false),
    ("args", "COMMAND", 0, false),
    ("pid", "PID", 5, true),
    ("ppid", "PPID", 5, true),
    ("pgid", "PGID", 5, true),
    ("etime", "ELAPSED", 7, false),
    ("nice", "NI", 5, true),
    ("rgroup", "RGROUP", 8, false),
    ("ruser", "RUSER", 8, false),
    ("time", "TIME", 5, true),
    ("tty", "TT", 6, false),
    ("vsz", "VSZ", 4, true),
    ("sid", "SID", 5, true),
    ("stat", "STAT", 4, false),
    ("rss", "RSS", 4, true),
    // POSIX's other names, and how full the processor was held
    ("pcpu", "%CPU", 5, true),
    ("uid", "UID", 5, true),
    ("gid", "GID", 5, true),
    ("stime", "STIME", 5, false),
    ("cmd", "CMD", 0, false),
];

pub fn ps(args: &[OsString]) -> Result<i32, i32> {
    // the letters of the other old way (ps aux, ps w) say nothing more than all of them, in full
    let mut a: Vec<OsString> = Vec::new();
    for x in args {
        if !(a.last().is_none_or(|l| !matches!(bytes(l), b"-o" | b"-p" | b"-u")) && !x.is_empty() && bytes(x).iter().all(|c| b"auxwe".contains(c))) {
            a.push(x.clone());
        }
    }
    let p = options("ps", &a, &Spec { short: "o:TwAefp:u:", long: &[], first: false })?;
    if let Some(x) = p.rest.first() {
        let x = shown(bytes(x));
        return Err(usage("ps", &format!("'{x}' is not known (a process by its number: -p)"), &format!("ไม่รู้จัก '{x}' (ดูโปรแกรมเดียวใช้ -p)")));
    }
    let names = Names::read();
    let mut cols: Vec<(&str, Vec<u8>, usize, bool)> = Vec::new();
    let mut add = |s: &[u8]| -> Result<(), i32> {
        for w in s.split(|c| *c == b',') {
            let (n, head) = match w.iter().position(|c| *c == b'=') {
                Some(i) => (&w[..i], Some(&w[i + 1..])),
                None => (w, None),
            };
            let n: &[u8] = match n {
                b"ni" => b"nice",
                b"tt" | b"tname" => b"tty",
                b"command" => b"args",
                b"ucmd" => b"comm",
                b"state" | b"s" => b"stat",
                b"pgrp" => b"pgid",
                b"sess" | b"session" => b"sid",
                b"euser" => b"user",
                b"egroup" => b"group",
                n => n,
            };
            let Some(c) = COLUMNS.iter().find(|c| c.0.as_bytes() == n) else {
                let l: Vec<&str> = COLUMNS.iter().map(|c| c.0).collect();
                say("ps", &format!("no such column: '{}' (there are {})", shown(n), l.join(",")));
                return Err(1);
            };
            let head = head.map_or_else(|| c.1.as_bytes().to_vec(), <[u8]>::to_vec);
            cols.push((c.0, head.clone(), if c.2 == 0 { 0 } else { c.2.max(width(&head)) }, c.3));
        }
        Ok(())
    };
    if !p.has('o') {
        add(if p.has('f') { b"user,pid,ppid,stime,tty,time,cmd" } else { b"pid,user,time,args" })?;
    }
    for (_, v) in p.opts.iter().filter(|o| o.0 == 'o') {
        add(v)?;
    }
    let mut list = match p.value('p') {
        None => all("ps")?,
        Some(v) => v.split(|c| matches!(c, b',' | b' ')).filter_map(|w| std::str::from_utf8(w).ok()?.parse::<u32>().ok()).filter_map(|n| Proc::read(&format!("/proc/{n}"))).collect(),
    };
    if let Some(u) = p.value('u') {
        let u: Vec<Option<u32>> = u.split(|c| matches!(c, b',' | b' ')).map(|w| names.uid(w)).collect();
        list.retain(|x| u.contains(&Some(x.uid.1)));
    }
    let code = i32::from(list.is_empty());
    if p.has('T') {
        // each of their threads
        list = list
            .iter()
            .flat_map(|x| {
                let d = format!("/proc/{}/task", x.pid);
                let mut t: Vec<i32> = std::fs::read_dir(&d).into_iter().flatten().filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok()).collect();
                t.sort_unstable();
                t.into_iter().filter_map(move |t| Proc::read(&format!("{d}/{t}")))
            })
            .collect();
    }
    let up = up();
    let now = time::now().0;
    let clock = Clock::here();
    // on a terminal a line stays a line
    let most = if p.has('w') { usize::MAX } else { procs::terminal(&io::stdout()).map_or(usize::MAX, |t| usize::from(t.1)) };
    let mut out = Out::new("ps");
    let mut put = |cells: Vec<Vec<u8>>, right: bool| {
        let mut l = Vec::new();
        let last = cells.len() - 1;
        for (i, (cell, c)) in cells.into_iter().zip(&cols).enumerate() {
            let gap = vec![b' '; c.2.saturating_sub(width(&cell))];
            if c.3 && right {
                l.extend_from_slice(&gap);
            }
            l.extend_from_slice(&cell);
            if i < last {
                if !c.3 || !right {
                    l.extend_from_slice(&gap);
                }
                l.push(b' ');
            }
        }
        if most < usize::MAX && width(&l) > most {
            let s = String::from_utf8_lossy(&l).into_owned();
            let mut w = 0;
            l = s.chars().take_while(|c| {
                w += char_width(*c);
                w <= most
            }).collect::<String>().into_bytes();
        }
        out.line(&l);
    };
    if cols.iter().any(|c| !c.1.is_empty()) {
        // a header stands at the left of its column, whichever side the numbers are on
        put(cols.iter().map(|c| c.1.clone()).collect(), false);
    }
    for x in &list {
        let who = |u: u32| names.person_or_number(u);
        let of = |g: u32| names.group_or_number(g);
        let age = (up - x.start as f64 / 100.0).max(0.0);
        let cell = |c: &str| -> Vec<u8> {
            match c {
                "user" => who(x.uid.1),
                "ruser" => who(x.uid.0),
                "group" => of(x.gid.1),
                "rgroup" => of(x.gid.0),
                "uid" => x.uid.1.to_string().into(),
                "gid" => x.gid.1.to_string().into(),
                "comm" => x.comm.iter().map(|c| if *c < b' ' || *c == 127 { b'?' } else { *c }).collect(),
                "pid" => x.pid.to_string().into(),
                "ppid" => x.ppid.to_string().into(),
                "pgid" => x.group.to_string().into(),
                "sid" => x.session.to_string().into(),
                "nice" => x.nice.to_string().into(),
                "time" => minutes(x.used / 100).into(),
                "etime" => format!("{:>5}", minutes(age as u64)).into(),
                "tty" => terminal(x.tty).into(),
                "vsz" => small(x.size >> 10).into(),
                "rss" => small(x.held * PAGE).into(),
                "pcpu" => format!("{:.1}", if age > 0.0 { x.used as f64 / age } else { 0.0 }).into(),
                "stime" => {
                    let at = now - age as i64;
                    time::format(if age < 86_400.0 { b"%H:%M" } else { b"%b%d" }, at, 0, &clock)
                }
                "stat" => {
                    let mut s = vec![x.state];
                    if x.held == 0 && x.state != b'Z' {
                        s.push(b'W');
                    }
                    if x.nice != 0 {
                        s.push(if x.nice < 0 { b'<' } else { b'N' });
                    }
                    s
                }
                _ => match x.line() {
                    None => [&b"["[..], &x.comm, b"]"].concat(),
                    // what it calls itself, where that is not what it was started as
                    Some(l) if last_name(x.word(0).strip_prefix(b"-").unwrap_or(x.word(0))).starts_with(&x.comm) => l,
                    Some(l) => [&b"{"[..], &x.comm, b"} ", &l].concat(),
                },
            }
        };
        put(cols.iter().map(|c| cell(c.0)).collect(), true);
    }
    Ok(out.done(code))
}

/// KiB in a page: 4 on x86-64; ARM64 may have 16 or 64, but Alpine's kernels have 4.
const PAGE: u64 = 4;

pub fn nohup(args: &[OsString]) -> Result<i32, i32> {
    let p = options("nohup", args, &Spec { short: "", long: &[], first: true })?;
    if p.rest.is_empty() {
        // POSIX: what is wrong here ends with 127
        missing("nohup");
        return Ok(127);
    }
    procs::ignore(1);
    let mut c = Command::new(&p.rest[0]);
    let (on, err) = (io::stdout().is_terminal(), io::stderr().is_terminal());
    if on || err {
        let mut to = None;
        if on {
            // here, or at home when it may not be made here; for its owner alone
            let home = std::env::var_os("HOME").map(|h| join(bytes(&h), b"nohup.out"));
            let mut last = None;
            for n in [Some(b"nohup.out".to_vec()), home].into_iter().flatten() {
                use std::os::unix::fs::OpenOptionsExt;
                match std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(os(&n)) {
                    Ok(f) => {
                        say("nohup", &format!("what it says goes to {}", shown(&n)));
                        to = Some(f);
                        break;
                    }
                    Err(e) => last = Some((n, e)),
                }
            }
            if let (None, Some((n, e))) = (&to, last) {
                say_of("nohup", &n, &e);
                return Ok(127);
            }
        }
        if err {
            let same = match &to {
                Some(f) => f.try_clone(),
                None => procs::again(&io::stdout()),
            };
            if let Ok(f) = same {
                c.stderr(f);
            }
        }
        if let Some(f) = to {
            c.stdout(f);
        }
    }
    Ok(become_it("nohup", &p.rest, &mut c))
}

pub fn setsid(args: &[OsString]) -> Result<i32, i32> {
    let p = options("setsid", args, &Spec { short: "c", long: &[("ctty", 'c')], first: true })?;
    if p.rest.is_empty() {
        return Err(missing("setsid"));
    }
    if procs::new_session().is_err() {
        // the first of a group cannot leave it: a child of ours can, and is not waited for
        return match Command::new("/proc/self/exe").arg0("setsid").args(args).spawn() {
            Ok(_) => Ok(0),
            Err(e) => {
                say("setsid", &why(&e));
                Ok(1)
            }
        };
    }
    if p.has('c') {
        // as it was found: where there is no terminal there is none to take
        let _ = procs::take_terminal(&io::stdin());
    }
    Ok(become_it("setsid", &p.rest, &mut Command::new(&p.rest[0])))
}

pub fn nice(args: &[OsString]) -> Result<i32, i32> {
    // -5: 5 less of the processor, the old way
    let mut a = args.to_vec();
    if let Some(n) = a.first().map(|a| bytes(a).to_vec()).filter(|b| b.len() > 1 && b[0] == b'-' && b[1..].iter().all(u8::is_ascii_digit)) {
        a.splice(..1, ["-n".into(), os(&n[1..])]);
    }
    let p = options("nice", &a, &Spec { short: "n:", long: &[("adjustment=", 'n')], first: true })?;
    let by = match p.value('n') {
        None => 10,
        Some(v) => number(v).ok_or_else(|| {
            say("nice", &format!("not a number: '{}'", shown(v)));
            1
        })?,
    };
    let now = procs::nice_of(0, 0).unwrap_or(0);
    if p.rest.is_empty() {
        if p.has('n') {
            return Err(missing("nice"));
        }
        let mut out = Out::new("nice");
        out.line(now.to_string().as_bytes());
        return Ok(out.done(0));
    }
    // not allowed: told, and run as it is (POSIX)
    if let Err(e) = procs::set_nice(0, 0, now.saturating_add(by).clamp(-20, 19)) {
        say("nice", &format!("stays at {now}: {}", why(&e)));
    }
    Ok(become_it("nice", &p.rest, &mut Command::new(&p.rest[0])))
}

fn number(v: &[u8]) -> Option<i32> {
    std::str::from_utf8(v).ok()?.parse().ok()
}

pub fn renice(args: &[OsString]) -> Result<i32, i32> {
    if helped("renice", args) {
        return Ok(0);
    }
    let mut i = 0;
    let mut which = 0;
    let kind = |a: &OsStr| match bytes(a) {
        b"-p" | b"--pid" => Some(0),
        b"-g" | b"--pgrp" => Some(1),
        b"-u" | b"--user" => Some(2),
        _ => None,
    };
    while let Some(k) = args.get(i).and_then(|a| kind(a)) {
        which = k;
        i += 1;
    }
    let more = args.get(i).is_some_and(|a| a == "-n");
    i += usize::from(more);
    let Some(v) = args.get(i) else { return Err(missing("renice")) };
    let Some(v) = number(bytes(v)) else {
        if bytes(v).starts_with(b"-") {
            let o = shown(bytes(v));
            return Err(usage("renice", &format!("unknown option '{o}'"), &format!("ไม่รู้จักตัวเลือก '{o}'")));
        }
        say("renice", &format!("not a number: '{}'", shown(bytes(v))));
        return Ok(1);
    };
    let mut code = 0;
    let mut any = false;
    let names = Names::read();
    for a in &args[i + 1..] {
        if let Some(k) = kind(a) {
            which = k;
            continue;
        }
        any = true;
        let id = if which == 2 { names.uid(bytes(a)) } else { number(bytes(a)).and_then(|n| u32::try_from(n).ok()) };
        let Some(id) = id else {
            say("renice", &format!("not known: '{}'", shown(bytes(a))));
            code = 1;
            continue;
        };
        let to = if more { procs::nice_of(which, id).map(|n| n.saturating_add(v)) } else { Ok(v) };
        if let Err(e) = to.and_then(|n| procs::set_nice(which, id, n.clamp(-20, 19))) {
            say("renice", &format!("{}: {}", shown(bytes(a)), if e.raw_os_error() == Some(3) { "no such process".into() } else { why(&e) }));
            code = 1;
        }
    }
    if !any {
        return Err(missing("renice"));
    }
    Ok(code)
}

pub fn time_cmd(args: &[OsString]) -> Result<i32, i32> {
    let p = options("time", args, &Spec { short: "pao:", long: &[("portability", 'p'), ("append", 'a'), ("output=", 'o')], first: true })?;
    if p.rest.is_empty() {
        return Err(missing("time"));
    }
    let mut to: Box<dyn Write> = match p.value('o') {
        None => Box::new(io::stderr()),
        Some(f) => match std::fs::OpenOptions::new().write(true).create(true).append(p.has('a')).truncate(!p.has('a')).open(os(f)) {
            Ok(h) => Box::new(h),
            Err(e) => {
                say_of("time", f, &e);
                return Ok(1);
            }
        },
    };
    // of the children waited for: fields 16 and 17 of our own line in /proc
    let used = || {
        let b = std::fs::read("/proc/self/stat").unwrap_or_default();
        let j = b.iter().rposition(|c| *c == b')').map_or(0, |j| j + 1);
        let f: Vec<u64> = String::from_utf8_lossy(&b[j..]).split_ascii_whitespace().map(|v| v.parse().unwrap_or(0)).collect();
        (f.get(13).copied().unwrap_or(0), f.get(14).copied().unwrap_or(0))
    };
    let from = std::time::Instant::now();
    // ^C is the command's; we still say how long it was
    phai_sys::signal::catch_term();
    let r = Command::new(&p.rest[0]).args(&p.rest[1..]).stdin(Stdio::inherit()).status();
    let real = from.elapsed().as_secs_f64();
    let (user, sys) = used();
    let code = match r {
        Ok(s) => {
            use std::os::unix::process::ExitStatusExt;
            s.code().unwrap_or(128 + s.signal().unwrap_or(0))
        }
        Err(e) => {
            say_of("time", bytes(&p.rest[0]), &e);
            if e.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        }
    };
    let (user, sys) = (user as f64 / 100.0, sys as f64 / 100.0);
    let mut s = String::new();
    for (n, v) in [("real", real), ("user", user), ("sys", sys)] {
        if p.has('p') {
            s += &format!("{n} {v:.2}\n");
        } else {
            let h = v as u64 / 3600;
            let m = v as u64 / 60 % 60;
            let sec = v - (v as u64 / 60 * 60) as f64;
            s += &if h > 0 { format!("{n}\t{h}h {m}m {sec:.2}s\n") } else { format!("{n}\t{m}m {sec:.2}s\n") };
        }
    }
    if let Err(e) = to.write_all(s.as_bytes()) {
        say("time", &why(&e));
    }
    Ok(code)
}

pub fn uptime(args: &[OsString]) -> Result<i32, i32> {
    options("uptime", args, &Spec { short: "", long: &[], first: false })?;
    let s = up() as u64;
    let (d, h, m) = (s / 86_400, s / 3600 % 24, s / 60 % 60);
    let mut l = time::format(b" %H:%M:%S up ", time::now().0, 0, &Clock::here());
    if d > 0 {
        l.extend(format!("{d} day{}, ", if d == 1 { "" } else { "s" }).bytes());
    }
    l.extend(if h > 0 { format!("{h:>2}:{m:02}, ") } else { format!("{m} min, ") }.bytes());
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    l.extend(format!(" load average: {}", load.split(' ').take(3).collect::<Vec<_>>().join(", ")).bytes());
    let mut out = Out::new("uptime");
    out.line(&l);
    Ok(out.done(0))
}

pub fn free(args: &[OsString]) -> Result<i32, i32> {
    let p = options("free", args, &Spec { short: "bkmgh", long: &[("bytes", 'b'), ("kibi", 'k'), ("mebi", 'm'), ("gibi", 'g'), ("human", 'h')], first: false })?;
    let t = std::fs::read_to_string("/proc/meminfo").map_err(|e| {
        say_of("free", b"/proc/meminfo", &e);
        1
    })?;
    // in KiB
    let get = |n: &str| t.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix(':')?.split_ascii_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
    let shown = |k: u64| match p.last_of("bkmgh") {
        Some('b') => (k << 10).to_string(),
        Some('m') => ((k + (1 << 9)) >> 10).to_string(),
        Some('g') => ((k + (1 << 19)) >> 20).to_string(),
        Some('h') => human(k << 10),
        _ => k.to_string(),
    };
    let (total, free) = (get("MemTotal"), get("MemFree"));
    let cache = get("Buffers") + get("Cached") + get("SReclaimable");
    let mut out = Out::new("free");
    let mut row = |n: &str, v: &[String]| out.line(format!("{n:<7}{}", v.iter().map(|v| format!("{v:>12}")).collect::<String>()).as_bytes());
    row("", &["total", "used", "free", "shared", "buff/cache", "available"].map(String::from));
    row("Mem:", &[total, total.saturating_sub(free + cache), free, get("Shmem"), cache, get("MemAvailable")].map(shown));
    row("Swap:", &[get("SwapTotal"), get("SwapTotal").saturating_sub(get("SwapFree")), get("SwapFree")].map(shown));
    Ok(out.done(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signals_by_name_and_number() {
        for (s, n) in [("9", 9), ("KILL", 9), ("sigkill", 9), ("0", 0), ("RTMIN", 35), ("rtmin+3", 38), ("SIGRTMAX-1", 63), ("sys", 31), ("CLD", 17)] {
            assert_eq!(signal(s.as_bytes()), Some(n), "{s}");
        }
        for s in ["", "SIG", "65", "-1", "NO", "RTMIN+30", "RTMAX+1", "RTMINx", "99999999999999"] {
            assert_eq!(signal(s.as_bytes()), None, "{s}");
        }
        for n in 1..=64 {
            if n < 32 || n > 34 {
                assert_eq!(signal(signal_name(n).as_bytes()), Some(n));
            }
        }
    }

    #[test]
    fn a_name_may_hold_anything() {
        let rest = "S 1 20 30 34816 -1 4194560 1 2 3 4 150 50 0 0 20 -5 1 0 777 8192 9 18446744073709551615";
        let p = Proc::parse(format!("42 (a) b (c) {rest}\n").as_bytes()).unwrap();
        assert_eq!((p.pid, &p.comm[..], p.state, p.ppid, p.group, p.session, p.used, p.nice, p.start, p.size, p.held), (42, &b"a) b (c"[..], b'S', 1, 20, 30, 200, -5, 777, 8192, 9));
        assert_eq!(terminal(p.tty), "pts/0");
        for bad in ["", "42", "42 (a", "42 (a)", "42 a) (b", "x (a) S 1", ")("] {
            assert!(Proc::parse(bad.as_bytes()).is_none(), "{bad}");
        }
    }

    #[test]
    fn in_few_columns() {
        assert_eq!([small(9999), small(76_800), small(2_202_010), small(200 << 20)], ["9999", "75m", "2.1g", "200g"]);
        assert_eq!([minutes(5), minutes(59_999), minutes(61_500), minutes(400_000)], ["0:05", "999:59", "17h05", "4d15"]);
        assert_eq!([terminal(0), terminal(0x0401), terminal(0x0440), terminal(0x8903), terminal(0x0501)], ["?", "tty1", "ttyS0", "pts/259", "console"]);
    }
}
