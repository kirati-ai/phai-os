//! `mount`, `umount` and `mountpoint` (mount(2), fstab(5), proc(5)): by hand, and all of /etc/fstab as the machine starts.

use super::df::{mounts, Mount};
use super::who::{real, There};
use crate::util::*;
use crate::volume;
use phai_sys::at::{major, minor, Dir, S_IFBLK};
use phai_sys::procs;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::process::CommandExt;

const FSTAB: &str = "/etc/fstab";

const RDONLY: u64 = 1;
const NOSUID: u64 = 2;
const NODEV: u64 = 4;
const NOEXEC: u64 = 8;
const REMOUNT: u64 = 32;
const BIND: u64 = 4096;
const MOVE: u64 = 8192;
const REC: u64 = 16384;
const SHARES: u64 = 0b1111 << 17;

/// Options that are the kernel's own numbers (sys/mount.h): name, put, taken away.
const FLAGS: [(&str, u64, u64); 41] = [
    ("ro", RDONLY, 0),
    ("rw", 0, RDONLY),
    ("nosuid", NOSUID, 0),
    ("suid", 0, NOSUID),
    ("nodev", NODEV, 0),
    ("dev", 0, NODEV),
    ("noexec", NOEXEC, 0),
    ("exec", 0, NOEXEC),
    ("sync", 16, 0),
    ("async", 0, 16),
    ("remount", REMOUNT, 0),
    ("mand", 64, 0),
    ("nomand", 0, 64),
    ("dirsync", 128, 0),
    ("nosymfollow", 256, 0),
    ("symfollow", 0, 256),
    ("noatime", 1024, 1 << 21 | 1 << 24),
    ("atime", 0, 1024),
    ("nodiratime", 2048, 0),
    ("diratime", 0, 2048),
    ("bind", BIND, 0),
    ("rbind", BIND | REC, 0),
    ("move", MOVE, 0),
    ("silent", 32768, 0),
    ("loud", 0, 32768),
    ("unbindable", 1 << 17, 0),
    ("runbindable", 1 << 17 | REC, 0),
    ("private", 1 << 18, 0),
    ("rprivate", 1 << 18 | REC, 0),
    ("slave", 1 << 19, 0),
    ("rslave", 1 << 19 | REC, 0),
    ("shared", 1 << 20, 0),
    ("rshared", 1 << 20 | REC, 0),
    ("relatime", 1 << 21, 1024 | 1 << 24),
    ("norelatime", 0, 1 << 21),
    ("iversion", 1 << 23, 0),
    ("noiversion", 0, 1 << 23),
    ("strictatime", 1 << 24, 1024 | 1 << 21),
    ("nostrictatime", 0, 1 << 24),
    ("lazytime", 1 << 25, 0),
    ("nolazytime", 0, 1 << 25),
];

/// Options for those who mount, never told to the kernel.
const OURS: [&str; 14] = ["defaults", "auto", "noauto", "nofail", "_netdev", "user", "users", "nouser", "owner", "group", "loop", "noloop", "nogroup", "noowner"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Asked {
    flags: u64,
    /// What was asked to be without (suid, dev, rw...).
    off: u64,
    /// Whether rw, or ro, was said.
    said: bool,
    /// What only the file system itself knows.
    data: String,
    nofail: bool,
    offset: u64,
}

impl Asked {
    /// Options as written, one after another: a later one wins. A comma within " " is the option's own.
    fn add(&mut self, list: &[u8]) -> Result<(), String> {
        let mut quoted = false;
        for o in list.split(|c| {
            quoted ^= *c == b'"';
            *c == b',' && !quoted
        }) {
            if o.is_empty() {
                continue;
            }
            let Ok(o) = std::str::from_utf8(o) else { return Err(format!("not an option: '{}'", shown(o))) };
            if let Some((_, on, off)) = FLAGS.iter().find(|f| f.0 == o) {
                self.flags = self.flags & !off | on;
                self.off = self.off & !on | off;
                self.said |= matches!(o, "ro" | "rw");
            } else if OURS.contains(&o) || o.starts_with("x-") || o.starts_with("comment=") {
                self.nofail |= o == "nofail";
                // one that others may mount can hold what others put there
                if matches!(o, "user" | "users") {
                    self.flags |= NOSUID | NODEV | NOEXEC;
                } else if matches!(o, "owner" | "group") {
                    self.flags |= NOSUID | NODEV;
                }
            } else if let Some(n) = o.strip_prefix("offset=") {
                self.offset = size(n.as_bytes()).ok_or_else(|| format!("not a size: '{n}'"))?;
            } else {
                if !self.data.is_empty() {
                    self.data.push(',');
                }
                self.data.push_str(o);
            }
        }
        Ok(())
    }
}

/// `-t ext4,vfat` or `-t noproc,sysfs` (all but these).
fn fits(kind: &[u8], list: Option<&[u8]>) -> bool {
    let Some(l) = list else { return true };
    let (not, l) = match l.strip_prefix(b"no") {
        // nfs is a file system, not "all but fs"
        Some(r) if !l.starts_with(b"nfs") => (true, r),
        _ => (false, l),
    };
    not != l.split(|c| *c == b',').any(|x| if not { x.strip_prefix(b"no").filter(|_| !x.starts_with(b"nfs")).unwrap_or(x) == kind } else { x == kind })
}

/// -O: each option must be there, or, with `no` before it, must not.
fn has(options: &[u8], list: Option<&[u8]>) -> bool {
    let is = |o: &[u8]| options.split(|c| *c == b',').any(|x| x == o);
    list.is_none_or(|l| l.split(|c| *c == b',').filter(|o| !o.is_empty()).all(|o| is(o) || !is(o) && o.strip_prefix(b"no").is_some_and(|r| !is(r))))
}

fn now() -> io::Result<Vec<Mount>> {
    Ok(mounts(&std::fs::read("/proc/self/mounts")?))
}

fn fstab() -> Result<Vec<Mount>, i32> {
    std::fs::read(FSTAB).map(|t| mounts(&t)).map_err(|e| {
        say_of("mount", FSTAB.as_bytes(), &e);
        1
    })
}

/// `UUID=`, `LABEL=`, with or without " ", to the device; anything else as it is.
fn device(name: &[u8]) -> Result<Vec<u8>, String> {
    for k in [&b"UUID"[..], b"LABEL"] {
        if let Some(v) = name.strip_prefix(k).and_then(|r| r.strip_prefix(b"=")) {
            let v = v.strip_prefix(b"\"").and_then(|v| v.strip_suffix(b"\"")).unwrap_or(v);
            return volume::find(k, v).ok_or_else(|| format!("no disk with {}={}", shown(k), shown(v)));
        }
    }
    Ok(name.to_vec())
}

struct Job {
    from: Vec<u8>,
    at: Vec<u8>,
    kind: Vec<u8>,
    asked: Asked,
}

struct How {
    dry: bool,
    said: bool,
    helper: bool,
}

/// A loop device that shows this file; the kernel lets go of it when it is unmounted.
fn looped(file: &[u8], offset: u64, read_only: &mut bool) -> io::Result<(Vec<u8>, std::fs::File)> {
    let open = |w: bool| std::fs::OpenOptions::new().read(true).write(w).open(os(file));
    let f = if *read_only {
        open(false)?
    } else {
        // a file on a disc that cannot be written is shown read-only
        open(true).or_else(|e| {
            if matches!(e.raw_os_error(), Some(1 | 13 | 30)) {
                *read_only = true;
                open(false)
            } else {
                Err(e)
            }
        })?
    };
    let control = std::fs::OpenOptions::new().read(true).write(true).open("/dev/loop-control")?;
    for _ in 0..64 {
        let n = procs::free_loop(&control)?;
        let name = format!("/dev/loop{n}");
        let dev = std::fs::OpenOptions::new().read(true).write(!*read_only).open(&name)?;
        match procs::loop_shows(&dev, &f, file, offset, *read_only) {
            // another took it in between
            Err(e) if e.raw_os_error() == Some(16) => {}
            // held open until it is mounted, or it would let go at once
            r => return r.map(|()| (name.into_bytes(), dev)),
        }
    }
    Err(io::Error::from_raw_os_error(16))
}

fn put(j: &Job, how: &How) -> io::Result<()> {
    let mut asked = j.asked.clone();
    let shares = asked.flags & SHARES;
    asked.flags &= !SHARES;
    let (from, at) = (os(&j.from), os(&j.at));
    let mount = |from: &OsStr, kind: &str, flags: u64, data: &str| if how.dry { Ok(()) } else { procs::mount_on(from, &at, kind, flags, data) };
    let share = || {
        if shares == 0 {
            return Ok(());
        }
        // each of them a call of its own, with nothing else
        let mut r = Ok(());
        for b in [1 << 17, 1 << 18, 1 << 19, 1 << 20] {
            if shares & b != 0 {
                r = mount(OsStr::new("none"), "", b | asked.flags & REC, "");
            }
        }
        r
    };
    if asked.flags & (BIND | MOVE) != 0 && asked.flags & REMOUNT == 0 {
        mount(&from, "", asked.flags & (BIND | MOVE | REC), "")?;
        // the kernel takes nothing else with a bind: what was asked besides it is asked after
        let more = asked.flags & !(BIND | MOVE | REC);
        if asked.flags & BIND != 0 && (more != 0 || asked.said) {
            // and it says all of them anew: those the folder's own disk has (nosuid, nodev...) stay unless told otherwise
            let mut all = Asked::default();
            if let (false, Ok(full)) = (how.dry, real(&j.at, There::All)) {
                if let Some(m) = now()?.iter().rev().find(|m| m.at == full) {
                    for o in m.options.split(|c| *c == b',').filter(|o| FLAGS.iter().any(|f| f.0.as_bytes() == *o)) {
                        let _ = all.add(o);
                    }
                }
            }
            if asked.said {
                all.flags &= !RDONLY;
            }
            if let Err(e) = mount(OsStr::new("none"), "", (all.flags & !asked.off) | more | BIND | REMOUNT, "") {
                // half of what was asked is not left standing: a folder meant to be read-only is not left open
                if !how.dry {
                    let _ = procs::unmount(&at, 2);
                }
                return Err(e);
            }
        }
        return share();
    }
    if asked.flags & REMOUNT != 0 {
        mount(&from, "", asked.flags, &asked.data)?;
        return share();
    }
    if shares != 0 && j.kind.is_empty() && j.from == b"none" {
        return share();
    }
    let kinds: Vec<Vec<u8>> = if j.kind.is_empty() || j.kind == b"auto" { Vec::new() } else { j.kind.split(|c| *c == b',').map(<[u8]>::to_vec).collect() };
    // a file system with a program of its own (mount.cifs, mount.ntfs-3g): only from the system's own folders
    if let (true, [k]) = (how.helper, &kinds[..]) {
        if !k.contains(&b'/') && !k.is_empty() {
            for d in ["/sbin", "/usr/sbin"] {
                let p = os(&[d.as_bytes(), b"/mount.", k].concat());
                if Dir::HERE.may(&p, 1) {
                    let mut o: Vec<String> = FLAGS.iter().filter(|f| f.1 != 0 && f.1.count_ones() == 1 && asked.flags & f.1 != 0).map(|f| f.0.to_string()).collect();
                    if asked.flags & RDONLY == 0 {
                        o.insert(0, "rw".into());
                    }
                    if !asked.data.is_empty() {
                        o.push(asked.data.clone());
                    }
                    if how.dry {
                        return Ok(());
                    }
                    let s = std::process::Command::new(&p).arg0(&p).arg(&from).arg(&at).arg("-o").arg(o.join(",")).status()?;
                    return if s.success() { share() } else { Err(io::Error::other(format!("mount.{} ended with {}", shown(k), s.code().unwrap_or(1)))) };
                }
            }
        }
    }
    let mut from = from;
    let mut keep = None;
    let st = Dir::HERE.stat(&from, true);
    let mut read_only = asked.flags & RDONLY != 0;
    // a kind that is on no disk (tmpfs) may be given any name, a file's too
    let nodev = std::fs::read_to_string("/proc/filesystems").unwrap_or_default();
    let on_disk = |k: &[u8]| !nodev.lines().any(|l| l.strip_prefix("nodev").is_some_and(|n| n.trim().as_bytes() == k));
    if st.as_ref().is_ok_and(|s| s.is_file()) && (kinds.is_empty() || kinds.iter().any(|k| on_disk(k))) {
        if how.dry {
            return Ok(());
        }
        let (n, h) = looped(&j.from, asked.offset, &mut read_only)?;
        if read_only && !how.dry && asked.flags & RDONLY == 0 {
            say("mount", &format!("{}: it cannot be written, so it is mounted read-only", shown(&j.from)));
        }
        from = os(&n);
        keep = Some(h);
    }
    let flags = asked.flags | u64::from(read_only);
    let tries: Vec<Vec<u8>> = if !kinds.is_empty() {
        kinds
    } else if let Some(v) = volume::of(bytes(&from)) {
        vec![v.kind.into()]
    } else {
        // POSIX says nothing; as everybody: each kind the kernel knows, in its order
        match st {
            Err(e) => return Err(e),
            Ok(_) => nodev.lines().filter(|l| !l.starts_with("nodev")).map(|l| l.trim().as_bytes().to_vec()).filter(|l| !l.is_empty()).collect(),
        }
    };
    let mut last = io::Error::from_raw_os_error(22);
    for k in &tries {
        let Ok(k) = std::str::from_utf8(k) else { continue };
        match mount(&from, k, flags, &asked.data) {
            Ok(()) => {
                drop(keep);
                return share();
            }
            // a disc that is not to be written, or a stick with its lock on
            Err(e) if matches!(e.raw_os_error(), Some(13 | 30)) && flags & RDONLY == 0 && !asked.said => {
                if mount(&from, k, flags | RDONLY, &asked.data).is_ok() {
                    say("mount", &format!("{} cannot be written: it is mounted read-only", shown(&j.from)));
                    return share();
                }
                last = e;
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn job(j: &Job, how: &How) -> i32 {
    let r = put(j, how);
    match r {
        Ok(()) => {
            if how.said {
                say("mount", &format!("{} on {}", shown(&j.from), shown(&j.at)));
            }
            0
        }
        Err(_) if j.asked.nofail => 0,
        Err(e) => {
            say("mount", &format!("{} on {}: {}", shown(&j.from), shown(&j.at), match e.raw_os_error() {
                Some(19) => "the kernel does not know this kind of file system".into(),
                Some(22) => "the kernel does not take it (the kind of file system, an option, or not a mount point)".into(),
                Some(15) => "not a disk".into(),
                _ => why(&e),
            }));
            255
        }
    }
}

pub fn mount(args: &[OsString]) -> Result<i32, i32> {
    let long = &[
        ("all", 'a'), ("fake", 'f'), ("internal-only", 'i'), ("no-mtab", 'n'), ("verbose", 'v'), ("read-only", 'r'), ("read-write", 'w'), ("rw", 'w'), ("types=", 't'),
        ("options=", 'o'), ("test-opts=", 'O'), ("bind", 'B'), ("rbind", 'R'), ("move", 'M'), ("label=", 'L'), ("uuid=", 'U'), ("make-shared", '1'), ("make-slave", '2'),
        ("make-private", '3'), ("make-unbindable", '4'), ("make-rshared", '5'), ("make-rslave", '6'), ("make-rprivate", '7'), ("make-runbindable", '8'),
    ];
    let p = options("mount", args, &Spec { short: "afinvrwt:o:O:BRMsL:U:", long, first: false })?;
    let how = How { dry: p.has('f'), said: p.has('v'), helper: !p.has('i') };
    let mut asked = Asked::default();
    for (c, v) in &p.opts {
        let l: &[u8] = match c {
            'o' => v,
            'r' => b"ro",
            'w' => b"rw",
            'B' => b"bind",
            'R' => b"rbind",
            'M' => b"move",
            '1' => b"shared",
            '2' => b"slave",
            '3' => b"private",
            '4' => b"unbindable",
            '5' => b"rshared",
            '6' => b"rslave",
            '7' => b"rprivate",
            '8' => b"runbindable",
            _ => continue,
        };
        asked.add(l).map_err(|e| {
            say("mount", &e);
            1
        })?;
    }
    let mut rest: Vec<Vec<u8>> = p.rest.iter().map(|r| bytes(r).to_vec()).collect();
    if let Some((c, v)) = p.opts.iter().find(|o| matches!(o.0, 'L' | 'U')) {
        rest.insert(0, [if *c == 'L' { &b"LABEL="[..] } else { b"UUID=" }, v].concat());
    }
    let trouble = |e: &io::Error| {
        say_of("mount", b"/proc/self/mounts", e);
        1
    };
    if p.has('a') {
        if !rest.is_empty() {
            return Err(usage("mount", "-a takes no names", "-a ไม่รับชื่อ"));
        }
        let there = now().map_err(|e| trouble(&e))?;
        let mut code = 0;
        for m in fstab()? {
            let off = m.options.split(|c| *c == b',').any(|o| o == b"noauto");
            if off || matches!(&m.kind[..], b"swap" | b"ignore") || matches!(&m.at[..], b"none" | b"swap") || !fits(&m.kind, p.value('t')) || !has(&m.options, p.value('O')) {
                continue;
            }
            let mut j = Job { from: m.from, at: m.at, kind: m.kind, asked: Asked::default() };
            let r = j.asked.add(&m.options).and_then(|()| {
                // -o and -r said here come after what the file says
                for (c, v) in &p.opts {
                    match c {
                        'o' => j.asked.add(v)?,
                        'r' => j.asked.add(b"ro")?,
                        _ => {}
                    }
                }
                j.from = device(&j.from)?;
                Ok(())
            });
            if let Err(e) = r {
                if !j.asked.nofail {
                    say("mount", &format!("{}: {e}", shown(&j.at)));
                    code = 1;
                }
                continue;
            }
            // there already; the name of one without a disk (a tmpfs) means nothing, and Phai Kernel does not keep it
            let at = real(&j.at, There::All).unwrap_or_else(|_| j.at.clone());
            let same = |x: &Mount| x.from == j.from || j.asked.flags & BIND != 0 || !j.from.starts_with(b"/") && x.kind == j.kind;
            if j.asked.flags & REMOUNT == 0 && there.iter().any(|x| x.at == at && same(x)) {
                continue;
            }
            code |= i32::from(job(&j, &how) != 0);
        }
        return Ok(code);
    }
    if rest.is_empty() {
        let alone = |c: &char| matches!(c, 't' | 'v' | 'n' | 'i');
        if p.opts.iter().any(|o| !alone(&o.0)) {
            return Err(missing("mount"));
        }
        let mut out = Out::new("mount");
        for m in now().map_err(|e| trouble(&e))?.iter().filter(|m| fits(&m.kind, p.value('t'))) {
            out.line(&[&m.from[..], b" on ", &m.at, b" type ", &m.kind, b" (", &m.options, b")"].concat());
        }
        return Ok(out.done(0));
    }
    if rest.len() > 2 {
        return Err(usage("mount", "a device and a folder, no more", "บอกอุปกรณ์กับโฟลเดอร์เท่านั้น"));
    }
    let kind = p.value('t').unwrap_or_default().to_vec();
    let mut j = Job { from: b"none".to_vec(), at: rest[rest.len() - 1].clone(), kind, asked: asked.clone() };
    if rest.len() == 2 {
        j.from = device(&rest[0]).map_err(|e| {
            say("mount", &e);
            1
        })?;
    } else if asked.flags & SHARES != 0 && asked.flags & !(SHARES | REC) == 0 {
        // --make-shared DIR: only how it is shared
    } else {
        // the other half from what is mounted (to change it), or from /etc/fstab
        let name = &rest[0];
        let full = real(name, There::All).unwrap_or_else(|_| name.clone());
        let list = if asked.flags & REMOUNT != 0 { now().map_err(|e| trouble(&e))? } else { fstab()? };
        let Some(m) = list.iter().rev().find(|m| m.at == full || m.at == *name || m.from == *name || m.from == full).cloned() else {
            say("mount", &format!("{}: {}", shown(name), if asked.flags & REMOUNT != 0 { "nothing is mounted there" } else { "not in /etc/fstab" }));
            return Ok(1);
        };
        let mut both = Asked::default();
        let r = if asked.flags & REMOUNT != 0 {
            // what stands as it is unless told otherwise: a disk mounted nosuid stays so when it is made read-only
            for o in m.options.split(|c| *c == b',').filter(|o| FLAGS.iter().any(|f| f.0.as_bytes() == *o)) {
                let _ = both.add(o);
            }
            both.said = false;
            Ok(())
        } else {
            both.add(&m.options)
        };
        let r = r.and_then(|()| p.opts.iter().filter(|o| o.0 == 'o').try_for_each(|o| both.add(&o.1))).and_then(|()| if p.has('r') { both.add(b"ro") } else { Ok(()) }).and_then(|()| if p.has('w') { both.add(b"rw") } else { Ok(()) });
        let r = r.and_then(|()| device(&m.from));
        j.from = r.map_err(|e| {
            say("mount", &format!("{}: {e}", shown(&m.at)));
            1
        })?;
        j.at.clone_from(&m.at);
        if j.kind.is_empty() {
            j.kind = m.kind;
        }
        j.asked = both;
    }
    Ok(job(&j, &how))
}

pub fn umount(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("all", 'a'), ("force", 'f'), ("lazy", 'l'), ("detach-loop", 'd'), ("read-only", 'r'), ("no-mtab", 'n'), ("internal-only", 'i'), ("types=", 't'), ("test-opts=", 'O'), ("verbose", 'v')];
    let p = options("umount", args, &Spec { short: "afldrnit:O:v", long, first: false })?;
    let list = now().map_err(|e| {
        say_of("umount", b"/proc/self/mounts", &e);
        1
    })?;
    let mut flags = 8;
    if p.has('f') {
        flags |= 1;
    }
    if p.has('l') {
        flags |= 2;
    }
    let mut code = 0;
    let mut away = |at: &[u8], from: Option<&[u8]>, asked: &[u8]| {
        let r = procs::unmount(&os(at), flags);
        let r = match r {
            Err(e) if e.raw_os_error() == Some(16) && p.has('r') => match procs::mount_on(OsStr::new("none"), &os(at), "", REMOUNT | RDONLY, "") {
                Ok(()) => {
                    say("umount", &format!("{} is in use: it is read-only now", shown(at)));
                    Ok(())
                }
                Err(_) => Err(e),
            },
            r => r,
        };
        match r {
            Ok(()) => {
                if p.has('v') {
                    say("umount", &format!("{} is off", shown(at)));
                }
                if let (true, Some(d)) = (p.has('d'), from.filter(|d| d.starts_with(b"/dev/loop"))) {
                    // one that lets go by itself has already
                    if let Ok(d) = std::fs::File::open(os(d)) {
                        let _ = procs::loop_lets_go(&d);
                    }
                }
            }
            Err(e) => {
                say("umount", &format!("{}: {}", shown(asked), match e.raw_os_error() {
                    Some(16) => "it is in use".into(),
                    Some(22) => "nothing is mounted there".into(),
                    _ => why(&e),
                }));
                code = 1;
            }
        }
    };
    if p.has('a') {
        // the last mounted first; the kernel's own only when they are named
        for m in list.iter().rev() {
            let own = matches!(&m.kind[..], b"proc" | b"sysfs" | b"devtmpfs" | b"devpts" | b"rootfs") || m.at == b"/";
            if fits(&m.kind, p.value('t')) && has(&m.options, p.value('O')) && (p.has('t') && m.at != b"/" || !own) {
                away(&m.at, Some(&m.from), &m.at);
            }
        }
        return Ok(code);
    }
    if p.rest.is_empty() {
        return Err(missing("umount"));
    }
    for a in &p.rest {
        let name = bytes(a);
        // where the server is gone the path cannot be looked at: it is taken as it stands
        let here = real(name, There::AllButLast).unwrap_or_else(|_| name.to_vec());
        let m = list.iter().rev().find(|m| m.at == here).or_else(|| list.iter().rev().find(|m| m.at == name)).or_else(|| list.iter().rev().find(|m| m.from == name || m.from == here));
        match m {
            Some(m) => away(&m.at, Some(&m.from), name),
            None => away(&here, None, name),
        }
    }
    Ok(code)
}

pub fn mountpoint(args: &[OsString]) -> Result<i32, i32> {
    let p = options("mountpoint", args, &Spec { short: "qdnx", long: &[("quiet", 'q'), ("fs-devno", 'd'), ("devno", 'x')], first: false })?;
    let [name] = &p.rest[..] else { return Err(if p.rest.is_empty() { missing("mountpoint") } else { usage("mountpoint", "one folder only", "บอกโฟลเดอร์ได้อันเดียว") }) };
    let mut out = Out::new("mountpoint");
    let fail = |w: String| {
        if !p.has('q') {
            say("mountpoint", &format!("{}: {w}", shown(bytes(name))));
        }
        Ok(1)
    };
    let st = match Dir::HERE.stat(name, true) {
        Ok(s) => s,
        Err(e) => return fail(why(&e)),
    };
    if p.has('x') {
        if st.kind() != S_IFBLK {
            return fail("not a disk".into());
        }
        out.line(format!("{}:{}", major(st.rdev), minor(st.rdev)).as_bytes());
        return Ok(out.done(0));
    }
    if !st.is_dir() {
        return fail("not a folder".into());
    }
    // another device than the folder above, or the root itself; one bound there from the same disk only the kernel's list tells
    let up = Dir::HERE.stat(&os(&join(bytes(name), b"..")), true);
    let full = real(bytes(name), There::All).unwrap_or_default();
    let m = now().ok().and_then(|l| l.into_iter().rev().find(|m| m.at == full));
    let is = m.is_some() || up.is_ok_and(|u| u.dev != st.dev || u.ino == st.ino);
    if p.has('d') {
        out.line(format!("{}:{}", major(st.dev), minor(st.dev)).as_bytes());
    } else if p.has('n') {
        out.line(&[&m.map_or(b"UNKNOWN".to_vec(), |m| m.from)[..], b" ", bytes(name)].concat());
    } else if !p.has('q') {
        out.line(&[bytes(name), if is { b" is a mountpoint" } else { b" is not a mountpoint" }].concat());
    }
    Ok(out.done(i32::from(!is)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_as_they_are_written() {
        let of = |l: &str| {
            let mut a = Asked::default();
            a.add(l.as_bytes()).map(|()| (a.flags, a.data))
        };
        assert_eq!(of("defaults"), Ok((0, String::new())));
        assert_eq!(of("ro,nosuid,size=1m,mode=755"), Ok((3, "size=1m,mode=755".into())));
        assert_eq!(of("ro,rw,,noatime,relatime"), Ok((1 << 21, String::new())));
        assert_eq!(of("noauto,nofail,x-systemd.automount,comment=a b,_netdev,user"), Ok((NOSUID | NODEV | NOEXEC, String::new())));
        assert_eq!(of("user,exec,suid"), Ok((NODEV, String::new())));
        assert_eq!(of("context=\"a:b,c\",ro"), Ok((1, "context=\"a:b,c\"".into())));
        assert!(of("offset=x").is_err());
    }

    #[test]
    fn which_ones() {
        assert!(fits(b"ext4", None) && fits(b"ext4", Some(b"vfat,ext4")) && !fits(b"ext4", Some(b"vfat")));
        assert!(!fits(b"proc", Some(b"noproc,sysfs")) && fits(b"ext4", Some(b"noproc,sysfs")) && !fits(b"sysfs", Some(b"noproc,sysfs")));
        assert!(fits(b"nfs", Some(b"nfs,nfs4")) && !fits(b"ext4", Some(b"nfs,nfs4")) && !fits(b"nfs4", Some(b"nonfs,nonfs4")));
        assert!(has(b"rw,_netdev", Some(b"_netdev")) && !has(b"rw", Some(b"_netdev")) && has(b"rw", Some(b"no_netdev")) && !has(b"rw,_netdev", Some(b"no_netdev")));
        assert!(has(b"noauto", Some(b"noauto")));
    }
}
