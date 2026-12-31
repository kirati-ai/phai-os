//! A role's own user: what a daemon becomes after it has taken what only root can take (its
//! ports), keeping only the capabilities it still needs (the security audit of 2026-12-10, item
//! 15: phai-dns, phai-dhcp and phai-ntp served as root the whole time).
//!
//! The way, in [`drop_to`]:
//! 1. every capability not kept is taken out of the bounding set (it can never come back, not even
//!    through a program run later);
//! 2. PR_SET_KEEPCAPS, then setgroups(0), setgid, setuid: the user's own ids, none of root's groups;
//! 3. capset: effective = permitted = what is kept, nothing inheritable; KEEPCAPS off again and
//!    PR_SET_NO_NEW_PRIVS on (a set-uid program run later gives nothing);
//! 4. checked from the kernel's own words (/proc/self/status, [`check`]): every uid and gid the
//!    user's, no groups, CapEff/CapPrm/CapBnd exactly what is kept, CapInh and CapAmb empty,
//!    NoNewPrivs on, and setuid(0) refused. Anything else is an error, and the daemon refuses to
//!    serve: never root by mistake.
//!
//! What if...
//! - the user is not there (a new machine, an update onto an older disk, someone removed it): it is
//!   made with BusyBox's addgroup/adduser -S, as phaid makes the roles' users ([`system_user`]);
//!   if that fails, an error (the daemon does not serve as root instead);
//! - the daemon is started again (a crash, the settings changed): it starts as root again, takes
//!   its ports again and drops again, so nothing it needs is lost;
//! - it is started by a person who is not root: an error that says so;
//! - threads: capabilities belong to a thread, so [`drop_to`] is called before any thread is made
//!   (each one made later starts with the caller's), and it refuses when it is not alone;
//! - a folder it writes in was made by root before (an older Phai), or someone put a link there:
//!   [`own_dir`] refuses a folder that is a link, gives the folder and the plain files in it to the
//!   user, never follows a link, and never gives a file with more than one name (a hard link
//!   made to /etc/shadow would otherwise be given away by root at the next start).

/// The capabilities Phai's roles keep (linux/capability.h).
pub const CAP_NET_BIND_SERVICE: u32 = 10;
pub const CAP_NET_RAW: u32 = 13;
pub const CAP_SYS_TIME: u32 = 25;

/// The bits of `caps` (each below 64).
pub fn mask(caps: &[u32]) -> u64 {
    caps.iter().filter(|&&c| c < 64).fold(0, |m, &c| m | 1u64 << c)
}

/// `name`'s uid and gid in /etc/passwd's text.
pub fn lookup(passwd: &str, name: &str) -> Option<(u32, u32)> {
    passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() > 3 && f[0] == name).then(|| Some((f[2].parse().ok()?, f[3].parse().ok()?)))?
    })
}

/// How a process stands, from /proc/PID/status.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Standing {
    /// real, effective, saved, file system
    pub uid: Vec<u32>,
    pub gid: Vec<u32>,
    pub groups: Vec<u32>,
    pub inh: u64,
    pub prm: u64,
    pub eff: u64,
    pub bnd: u64,
    pub amb: u64,
    pub no_new_privs: bool,
    pub threads: u32,
}

/// /proc/PID/status read (proc(5)); None when a line it needs is missing or not a number.
pub fn parse_status(text: &str) -> Option<Standing> {
    let mut s = Standing::default();
    let (mut have_uid, mut have_caps) = (false, 0);
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        let nums = || v.split_whitespace().map(|n| n.parse::<u32>().ok()).collect::<Option<Vec<u32>>>();
        let hex = || u64::from_str_radix(v, 16).ok();
        match k {
            "Uid" => {
                s.uid = nums()?;
                have_uid = s.uid.len() == 4;
            }
            "Gid" => s.gid = nums()?,
            "Groups" => s.groups = nums()?,
            "CapInh" => (s.inh, have_caps) = (hex()?, have_caps + 1),
            "CapPrm" => (s.prm, have_caps) = (hex()?, have_caps + 1),
            "CapEff" => (s.eff, have_caps) = (hex()?, have_caps + 1),
            "CapBnd" => (s.bnd, have_caps) = (hex()?, have_caps + 1),
            // older kernels (before 4.3) have no ambient set: then there is none
            "CapAmb" => s.amb = hex()?,
            "NoNewPrivs" => s.no_new_privs = v == "1",
            "Threads" => s.threads = v.parse().ok()?,
            _ => {}
        }
    }
    (have_uid && s.gid.len() == 4 && have_caps == 4).then_some(s)
}

/// What is wrong with `s` for a process that should be `who` holding exactly `keep` (a mask);
/// empty when it is right. `last_cap` is the kernel's highest capability (the bounding set holds
/// nothing above it whatever is asked).
pub fn check(s: &Standing, who: (u32, u32), keep: u64, last_cap: u32) -> Vec<String> {
    check_with_groups(s, who, keep, last_cap, &[])
}

/// [`check`] for a process that keeps exactly the supplementary `groups` (in any order).
pub fn check_with_groups(s: &Standing, who: (u32, u32), keep: u64, last_cap: u32, groups: &[u32]) -> Vec<String> {
    let mut wrong = Vec::new();
    let known = if last_cap >= 63 { u64::MAX } else { (1u64 << (last_cap + 1)) - 1 };
    let keep = keep & known;
    if s.uid.iter().any(|&u| u != who.0) {
        wrong.push(format!("uids {:?}, not all {}", s.uid, who.0));
    }
    if s.gid.iter().any(|&g| g != who.1) {
        wrong.push(format!("gids {:?}, not all {}", s.gid, who.1));
    }
    let (mut have, mut want) = (s.groups.clone(), groups.to_vec());
    have.sort_unstable();
    want.sort_unstable();
    if have != want {
        if want.is_empty() {
            wrong.push(format!("still in groups {:?}", s.groups));
        } else {
            wrong.push(format!("in groups {:?}, not {:?}", s.groups, groups));
        }
    }
    for (name, have) in [("effective", s.eff), ("permitted", s.prm), ("bounding", s.bnd)] {
        if have != keep {
            wrong.push(format!("{name} capabilities {have:016x}, not {keep:016x}"));
        }
    }
    if s.inh != 0 {
        wrong.push(format!("inheritable capabilities {:016x}", s.inh));
    }
    if s.amb != 0 {
        wrong.push(format!("ambient capabilities {:016x}", s.amb));
    }
    if !s.no_new_privs {
        wrong.push("no_new_privs is off".into());
    }
    wrong
}

/// Kept while /etc/passwd and /etc/group are changed; let go with the file. Each daemon makes its own user as it starts and phaid makes
/// others at the same time: `addgroup` reads the whole file, writes it anew and puts it in the old one's place, so of two at once one is
/// lost (seen on 2026-12-30: ten roles turned on one after another, and the mail's group gone). None where /run cannot be written:
/// then `addgroup` cannot write either and says so itself.
#[cfg(unix)]
pub fn alone() -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open("/run/phai-account.lock").ok()?;
    f.lock().ok()?;
    Some(f)
}

/// A system user with its own group, no login and no shell (BusyBox's addgroup/adduser -S), made
/// when it is not there yet; its uid and gid. Lifted from phaid (the roles' users, made when a role
/// is turned on), so a daemon can make its own the same way.
#[cfg(unix)]
pub fn system_user(user: &str, home: &str) -> Result<(u32, u32), String> {
    let has = |file: &str| std::fs::read_to_string(file).unwrap_or_default().lines().any(|l| l.split(':').next() == Some(user));
    let run = |args: &[&str]| -> Result<(), String> {
        let o = std::process::Command::new(args[0]).args(&args[1..]).output().map_err(|e| format!("{}: {e}", args[0]))?;
        if o.status.success() {
            Ok(())
        } else {
            // how it ended too: one ended by a signal says nothing of its own
            Err(format!("{}: {} ({})", args.join(" "), String::from_utf8_lossy(&o.stderr).trim(), o.status))
        }
    };
    // looked at again once alone: another may have made it while this one waited
    let _alone = if has("/etc/group") && has("/etc/passwd") { None } else { alone() };
    if !has("/etc/group") {
        run(&["addgroup", "-S", user])?;
    }
    if !has("/etc/passwd") {
        run(&["adduser", "-S", "-D", "-H", "-h", home, "-s", "/sbin/nologin", "-G", user, user])?;
    }
    let ids = lookup(&std::fs::read_to_string("/etc/passwd").unwrap_or_default(), user).ok_or_else(|| format!("{user} is not in /etc/passwd after adduser"))?;
    if ids.0 == 0 || ids.1 == 0 {
        // a user that is root by another name drops nothing
        return Err(format!("{user} has uid {} gid {}: refusing to run as root", ids.0, ids.1));
    }
    Ok(ids)
}

/// A folder of the role's own, given to `who` with `mode`, and the plain files in it (each with
/// one name only) given to `who` too: what an older Phai wrote there as root is the user's now.
/// A link in the folder's place is refused, links in it are left alone.
#[cfg(unix)]
pub fn own_dir(path: &str, who: (u32, u32), mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    match std::fs::symlink_metadata(path) {
        Ok(m) if !m.file_type().is_dir() => return Err(std::io::Error::other(format!("{path} is not a folder (a link or a file is in its place)"))),
        Ok(_) => {}
        Err(_) => std::fs::create_dir_all(path)?,
    }
    std::os::unix::fs::lchown(path, Some(who.0), Some(who.1))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    for e in std::fs::read_dir(path)?.flatten() {
        let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
        if m.file_type().is_file() && m.nlink() == 1 && (m.uid(), m.gid()) != who {
            std::os::unix::fs::lchown(e.path(), Some(who.0), Some(who.1))?;
        }
    }
    Ok(())
}

/// Becomes `who` keeping only `keep` (capability numbers), as the module says, and checks it.
/// Call it once, before any thread is made.
#[cfg(target_os = "linux")]
pub fn drop_to(who: (u32, u32), keep: &[u32]) -> Result<(), String> {
    drop_to_with_groups(who, keep, &[])
}

/// [`drop_to`], keeping the supplementary `groups` too (phai-vpn keeps `shadow` to read who is
/// closed). Nothing else differs.
#[cfg(target_os = "linux")]
pub fn drop_to_with_groups(who: (u32, u32), keep: &[u32], groups: &[u32]) -> Result<(), String> {
    use std::io::Error;
    #[repr(C)]
    struct Header {
        version: u32,
        pid: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Data {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    extern "C" {
        fn prctl(option: i32, ...) -> i32;
        fn capset(h: *mut Header, d: *const Data) -> i32;
        fn setgroups(n: usize, list: *const u32) -> i32;
        fn setgid(gid: u32) -> i32;
        fn setuid(uid: u32) -> i32;
        fn geteuid() -> u32;
    }
    const PR_SET_KEEPCAPS: i32 = 8;
    const PR_CAPBSET_DROP: i32 = 24;
    const PR_SET_NO_NEW_PRIVS: i32 = 38;
    const VERSION_3: u32 = 0x2008_0522;
    let status = || std::fs::read_to_string("/proc/self/status").ok().and_then(|t| parse_status(&t));
    // SAFETY: plain system calls on numbers.
    if unsafe { geteuid() } != 0 {
        return Err("not started as root: it cannot take its port nor become its user".into());
    }
    let now = status().ok_or("/proc/self/status cannot be read")?;
    if now.threads != 1 {
        return Err(format!("{} threads: capabilities belong to one thread, so it drops before making any", now.threads));
    }
    let last: u32 = std::fs::read_to_string("/proc/sys/kernel/cap_last_cap").ok().and_then(|t| t.trim().parse().ok()).unwrap_or(40).min(63);
    let keep_mask = mask(keep);
    // SAFETY: prctl, setgroups/setgid/setuid and capset on values made here; one thread (checked).
    unsafe {
        for cap in (0..=last).filter(|c| keep_mask & (1u64 << c) == 0) {
            if prctl(PR_CAPBSET_DROP, cap as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong) != 0 {
                return Err(format!("dropping capability {cap} from the bounding set: {}", Error::last_os_error()));
            }
        }
        if prctl(PR_SET_KEEPCAPS, 1 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong) != 0 {
            return Err(format!("PR_SET_KEEPCAPS: {}", Error::last_os_error()));
        }
        // groups, then gid, then uid, so it cannot come back
        if setgroups(groups.len(), if groups.is_empty() { std::ptr::null() } else { groups.as_ptr() }) != 0 || setgid(who.1) != 0 || setuid(who.0) != 0 {
            return Err(format!("becoming {}:{}: {}", who.0, who.1, Error::last_os_error()));
        }
        let lo = keep_mask as u32;
        let hi = (keep_mask >> 32) as u32;
        let data = [Data { effective: lo, permitted: lo, inheritable: 0 }, Data { effective: hi, permitted: hi, inheritable: 0 }];
        let mut h = Header { version: VERSION_3, pid: 0 };
        if capset(&mut h, data.as_ptr()) != 0 {
            return Err(format!("capset: {}", Error::last_os_error()));
        }
        if prctl(PR_SET_KEEPCAPS, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong) != 0 {
            return Err(format!("PR_SET_KEEPCAPS off: {}", Error::last_os_error()));
        }
        if prctl(PR_SET_NO_NEW_PRIVS, 1 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong) != 0 {
            return Err(format!("PR_SET_NO_NEW_PRIVS: {}", Error::last_os_error()));
        }
        if setuid(0) == 0 {
            return Err("setuid(0) still works after the drop".into());
        }
    }
    let after = status().ok_or("/proc/self/status cannot be read after the drop")?;
    let wrong = check_with_groups(&after, who, keep_mask, last, groups);
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("after the drop: {}", wrong.join("; ")))
    }
}

/// The names of `keep`, for a log line.
pub fn names(keep: &[u32]) -> String {
    if keep.is_empty() {
        return "no capabilities".into();
    }
    keep.iter()
        .map(|&c| match c {
            CAP_NET_BIND_SERVICE => "CAP_NET_BIND_SERVICE".to_string(),
            CAP_NET_RAW => "CAP_NET_RAW".to_string(),
            CAP_SYS_TIME => "CAP_SYS_TIME".to_string(),
            n => format!("capability {n}"),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real /proc/self/status of a process that dropped to uid 101 keeping CAP_NET_BIND_SERVICE
    /// and CAP_NET_RAW (the shape of Linux 6.x; lines it does not read left in).
    const DROPPED: &str = "Name:\tphai-dhcp\nUmask:\t0022\nState:\tS (sleeping)\nTgid:\t2412\nPid:\t2412\nPPid:\t1\n\
Uid:\t101\t101\t101\t101\nGid:\t102\t102\t102\t102\nFDSize:\t64\nGroups:\t \nThreads:\t1\n\
CapInh:\t0000000000000000\nCapPrm:\t0000000000002400\nCapEff:\t0000000000002400\nCapBnd:\t0000000000002400\nCapAmb:\t0000000000000000\n\
NoNewPrivs:\t1\nSeccomp:\t0\n";

    #[test]
    fn masks_are_the_kernels_bits() {
        assert_eq!(mask(&[]), 0);
        assert_eq!(mask(&[CAP_NET_BIND_SERVICE, CAP_NET_RAW]), 0x2400);
        assert_eq!(mask(&[CAP_SYS_TIME]), 0x0200_0000);
        assert_eq!(mask(&[64, 99]), 0, "beyond the mask: nothing, never a panic");
        assert_eq!(names(&[]), "no capabilities");
        assert_eq!(names(&[CAP_SYS_TIME]), "CAP_SYS_TIME");
    }

    #[test]
    fn users_are_found_by_name_only() {
        let p = "root:x:0:0:root:/root:/bin/ash\nphai-dns:x:101:102:Linux User,,,:/var/lib/phai-dns:/sbin/nologin\nphai-dnsx:x:5:5::/:/x\nbroken:x:a:b::/:/x\n";
        assert_eq!(lookup(p, "phai-dns"), Some((101, 102)));
        assert_eq!(lookup(p, "phai-dhcp"), None);
        assert_eq!(lookup(p, "phai-dn"), None);
        assert_eq!(lookup(p, "broken"), None);
        assert_eq!(lookup("", "root"), None);
    }

    #[test]
    fn a_dropped_process_is_right() {
        let s = parse_status(DROPPED).unwrap();
        assert_eq!(s.uid, [101; 4]);
        assert_eq!(s.threads, 1);
        assert!(s.groups.is_empty());
        assert!(check(&s, (101, 102), mask(&[CAP_NET_BIND_SERVICE, CAP_NET_RAW]), 40).is_empty());
        // asked for less than it holds: said
        assert_eq!(check(&s, (101, 102), mask(&[CAP_NET_BIND_SERVICE]), 40).len(), 3);
    }

    #[test]
    fn root_or_anything_left_over_is_wrong() {
        let root = DROPPED.replace("101\t101\t101\t101", "0\t0\t0\t0").replace("0000000000002400", "000001ffffffffff");
        let s = parse_status(&root).unwrap();
        let w = check(&s, (101, 102), 0x2400, 40);
        assert!(w.iter().any(|w| w.starts_with("uids")), "{w:?}");
        assert!(w.iter().any(|w| w.starts_with("effective")), "{w:?}");
        // one id left behind (the saved uid) is enough to be wrong
        let saved = parse_status(&DROPPED.replace("101\t101\t101\t101", "101\t101\t0\t101")).unwrap();
        assert_eq!(check(&saved, (101, 102), 0x2400, 40).len(), 1);
        // root's groups kept
        let groups = parse_status(&DROPPED.replace("Groups:\t \n", "Groups:\t0 1 2 \n")).unwrap();
        assert_eq!(check(&groups, (101, 102), 0x2400, 40), ["still in groups [0, 1, 2]"]);
        // phai-vpn keeps shadow: exactly the groups asked, in any order
        assert!(check_with_groups(&groups, (101, 102), 0x2400, 40, &[2, 0, 1]).is_empty());
        assert_eq!(check_with_groups(&groups, (101, 102), 0x2400, 40, &[42]).len(), 1);
        // something inheritable or ambient, or no_new_privs off
        let inh = parse_status(&DROPPED.replace("CapInh:\t0000000000000000", "CapInh:\t0000000000000400").replace("NoNewPrivs:\t1", "NoNewPrivs:\t0")).unwrap();
        assert_eq!(check(&inh, (101, 102), 0x2400, 40).len(), 2);
        let amb = parse_status(&DROPPED.replace("CapAmb:\t0000000000000000", "CapAmb:\t0000000000002000")).unwrap();
        assert_eq!(check(&amb, (101, 102), 0x2400, 40).len(), 1);
    }

    #[test]
    fn the_bounding_set_is_judged_by_the_kernels_last_capability() {
        // a kernel whose last capability is 12 cannot hold CAP_NET_RAW (13) in any set
        let s = parse_status(&DROPPED.replace("0000000000002400", "0000000000000400")).unwrap();
        assert!(check(&s, (101, 102), 0x2400, 12).is_empty());
        assert!(!check(&s, (101, 102), 0x2400, 40).is_empty());
        assert!(check(&parse_status(&DROPPED).unwrap(), (101, 102), 0x2400, 63).is_empty());
    }

    /// On Linux as root (the installed Server): a child forked alone drops to nobody keeping
    /// CAP_NET_BIND_SERVICE, then binds port 80 (kept) but cannot set the clock nor read
    /// /etc/shadow (dropped), and a second drop with two threads is refused. Not root: skipped.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_child_drops_to_nobody_keeping_one_capability() {
        extern "C" {
            fn fork() -> i32;
            fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
            fn _exit(code: i32) -> !;
            fn geteuid() -> u32;
            fn settimeofday(tv: *const [i64; 2], tz: *const u8) -> i32;
        }
        // SAFETY: plain system calls; the child only calls what it is given below and _exit.
        if unsafe { geteuid() } != 0 {
            eprintln!("not root: skipped");
            return;
        }
        let nobody = lookup(&std::fs::read_to_string("/etc/passwd").unwrap(), "nobody").unwrap();
        // SAFETY: fork(2); the child runs only the closure below, then _exit.
        let pid = unsafe { fork() };
        assert!(pid >= 0);
        if pid == 0 {
            let code = (|| {
                if drop_to(nobody, &[CAP_NET_BIND_SERVICE]).is_err() {
                    return 10;
                }
                if std::net::TcpListener::bind(("127.0.0.1", 80)).is_err() && std::net::TcpListener::bind(("127.0.0.1", 81)).is_err() {
                    return 11;
                }
                if std::fs::read("/etc/shadow").is_ok() {
                    return 12;
                }
                // the clock set to what it is now (were it allowed, nothing would move)
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                // SAFETY: settimeofday(2) with a timeval on the stack and no time zone.
                if unsafe { settimeofday(&[now.as_secs() as i64, now.subsec_micros() as i64], std::ptr::null()) } == 0 {
                    return 13;
                }
                let _t = std::thread::spawn(|| std::thread::sleep(std::time::Duration::from_secs(2)));
                if drop_to(nobody, &[]).is_ok() {
                    return 14;
                }
                0
            })();
            // SAFETY: _exit(2) ends the forked child without running the parent's test harness.
            unsafe { _exit(code) };
        }
        let mut status = 0;
        // SAFETY: waitpid(2) on the child forked above, into a local.
        assert_eq!(unsafe { waitpid(pid, &mut status, 0) }, pid);
        assert_eq!((status >> 8) & 0xff, 0, "the child's code (10 drop, 11 bind, 12 shadow, 13 clock, 14 two threads)");
    }

    #[test]
    fn a_status_cut_short_or_odd_is_not_believed() {
        assert_eq!(parse_status(""), None);
        assert_eq!(parse_status(&DROPPED.replace("CapEff:\t0000000000002400\n", "")), None);
        assert_eq!(parse_status(&DROPPED.replace("Uid:\t101\t101\t101\t101", "Uid:\t101\t101")), None);
        assert_eq!(parse_status(&DROPPED.replace("CapPrm:\t0000000000002400", "CapPrm:\tzz")), None);
        // an older kernel without CapAmb: none
        let s = parse_status(&DROPPED.replace("CapAmb:\t0000000000000000\n", "")).unwrap();
        assert_eq!(s.amb, 0);
    }
}
