//! The person whose desktop this is: programs run as them, never as root (desktop/docs/blueprint.md
//! 3; the installer makes the account and names it in /etc/phai/desktop-user). Read from
//! /etc/passwd and /etc/group as passwd(5) and group(5) lay them out.

/// Where the installer names the person (one login name).
pub const DESKTOP_USER: &str = "/etc/phai/desktop-user";

/// The live CD's own person, made when the CD starts (no password: nobody logs in as them).
pub const LIVE_USER: &str = "phai";
pub const LIVE_FULL_NAME: &str = "ผู้ทดลองใช้";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub full_name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    /// Every group they are in, their own first.
    pub groups: Vec<u32>,
}

impl Account {
    /// Their runtime directory (XDG Base Directory: theirs alone, mode 0700).
    pub fn runtime(&self) -> String {
        format!("/run/user/{}", self.uid)
    }

    /// What every program of theirs is given: who they are and where their things live.
    pub fn env(&self) -> Vec<(String, String)> {
        let rt = self.runtime();
        vec![
            ("HOME".into(), self.home.clone()),
            ("USER".into(), self.name.clone()),
            ("LOGNAME".into(), self.name.clone()),
            ("SHELL".into(), "/bin/sh".into()),
            ("XDG_RUNTIME_DIR".into(), rt.clone()),
            ("XDG_CONFIG_HOME".into(), format!("{}/.config", self.home)),
            ("DBUS_SESSION_BUS_ADDRESS".into(), format!("unix:path={rt}/bus")),
        ]
    }
}

/// Does `job` with the person's own rights on files, not root's: in a thread of its own whose file
/// system uid, gid and groups are theirs (setfsuid(2), credentials(7): each thread has its own), so
/// whatever a program of theirs put in the way (a link from ~/.config/phai to /etc) reaches
/// nothing they could not write themselves, and what is made is theirs with no chown after.
/// An error, and nothing done, when the rights could not be taken.
#[cfg(target_os = "linux")]
pub fn as_person<T: Send>(a: &Account, job: impl FnOnce() -> std::io::Result<T> + Send) -> std::io::Result<T> {
    extern "C" {
        fn syscall(n: i64, ...) -> i64;
    }
    // asm/unistd.h's numbers; the raw calls change this thread alone (the C library's setgroups
    // changes every thread of the program)
    #[cfg(target_arch = "x86_64")]
    const CALLS: (i64, i64, i64) = (116, 123, 122);
    #[cfg(not(target_arch = "x86_64"))]
    const CALLS: (i64, i64, i64) = (159, 152, 151);
    let (setgroups, setfsgid, setfsuid) = CALLS;
    let run = || {
        // SAFETY: setgroups reads `groups.len()` u32s of a live slice; the other two take an id. They
        // change this thread's rights only, and the thread ends with the job.
        let (groups, gid, uid) = unsafe {
            let groups = syscall(setgroups, a.groups.len(), a.groups.as_ptr());
            syscall(setfsgid, a.gid as i64);
            syscall(setfsuid, a.uid as i64);
            // they say nothing of a failure: asked for an id that cannot be, they tell the one now
            (groups, syscall(setfsgid, -1i64), syscall(setfsuid, -1i64))
        };
        if groups != 0 || (gid, uid) != (a.gid as i64, a.uid as i64) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        job()
    };
    std::thread::scope(|s| s.spawn(run).join().unwrap_or_else(|_| Err(std::io::Error::other("the job ended badly"))))
}

/// Anywhere else (the pictures and tests on Windows) there is one person.
#[cfg(not(target_os = "linux"))]
pub fn as_person<T: Send>(_: &Account, job: impl FnOnce() -> std::io::Result<T> + Send) -> std::io::Result<T> {
    job()
}

/// `name`'s account from the texts of /etc/passwd and /etc/group; None if there is none, or it is
/// root's (uid 0), since no program of the desktop runs as root.
pub fn find(passwd: &str, group: &str, name: &str) -> Option<Account> {
    let line = passwd.lines().find(|l| l.split(':').next() == Some(name))?;
    let f: Vec<&str> = line.split(':').collect();
    if f.len() < 7 {
        return None;
    }
    let (uid, gid) = (f[2].parse::<u32>().ok()?, f[3].parse::<u32>().ok()?);
    if uid == 0 {
        return None;
    }
    let mut groups = vec![gid];
    for g in group.lines() {
        let gf: Vec<&str> = g.split(':').collect();
        if gf.len() >= 4 && gf[3].split(',').any(|m| m.trim() == name) {
            if let Ok(n) = gf[2].parse::<u32>() {
                if !groups.contains(&n) {
                    groups.push(n);
                }
            }
        }
    }
    let full = f[4].split(',').next().unwrap_or("");
    Some(Account { name: name.into(), full_name: if full.is_empty() { name.into() } else { full.into() }, uid, gid, home: f[5].into(), groups })
}

/// The people who can log in on this desktop, from /etc/passwd's text (passwd(5)): accounts
/// with a uid from 1000 (the first one adduser gives) below 60000 (nobody's range), a shell that
/// is not nologin or false; in the file's order (the first made first).
pub fn people(passwd: &str, group: &str) -> Vec<Account> {
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let uid: u32 = f.get(2)?.parse().ok()?;
            let shell = *f.get(6)?;
            ((1000..60000).contains(&uid) && !shell.ends_with("nologin") && !shell.ends_with("false")).then(|| find(passwd, group, f[0]))?
        })
        .collect()
}

/// `name`'s password hash from the text of /etc/shadow (shadow(5): name:hash:...); None when there
/// is no such line or the account has no password that can log in ("!", "*", empty).
pub fn shadow_hash<'a>(shadow: &'a str, name: &str) -> Option<&'a str> {
    let line = shadow.lines().find(|l| l.split(':').next() == Some(name))?;
    let h = line.split(':').nth(1)?;
    h.starts_with('$').then_some(h)
}

/// The office's ids (phai-directory: 20000-59999, everyone's group 19999).
pub const OFFICE_GID: u32 = 19999;

/// Whether `a` is an office person (signed in through the Server, remembered here).
pub fn is_office(a: &Account) -> bool {
    (20000..=59999).contains(&a.uid) && a.gid == OFFICE_GID
}

/// The file a Desktop keeps of its office (phai-link's `Kept`).
pub const OFFICE_FILE: &str = "/etc/phai/link/office";

/// The office's Server name from that file's text (`KEY NAME MYNAME [ADDRESS]`); None when
/// the machine is in no office.
pub fn office_name(text: &str) -> Option<String> {
    office_of(text).map(|o| o.0)
}

/// The whole of that file: the Server's name, this machine's name in the office, and where the
/// Server was last found (a file written before addresses were kept has none).
pub fn office_of(text: &str) -> Option<(String, String, Option<String>)> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    let mut f = line.split(' ');
    let key = f.next()?;
    let name = f.next()?;
    let mine = f.next()?;
    (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) && !name.is_empty() && !mine.is_empty()).then(|| (name.to_string(), mine.to_string(), f.next().filter(|a| !a.is_empty()).map(str::to_string)))
}

/// Whether `name` is one of the machine's owners: a member of the group wheel (group(5)).
pub fn is_owner(group: &str, name: &str) -> bool {
    group.lines().any(|g| {
        let f: Vec<&str> = g.split(':').collect();
        f.len() >= 4 && f[0] == "wheel" && f[3].split(',').any(|m| m.trim() == name)
    })
}

/// Whether the login page asks the phone's code after the password: `code = on` in /etc/phai/login.conf. Off unless said so (the owner,
/// 2026-12-31); what only an owner may do (`sudo_try`), the admin's web pages and Phai Security ask it whatever this says.
pub fn login_asks_code(conf: &str) -> bool {
    let said = |l: &str| l.split('#').next().and_then(|l| l.split_once('=')).filter(|(k, _)| k.trim() == "code").map(|(_, v)| v.trim() == "on");
    conf.lines().filter_map(said).next_back().unwrap_or(false)
}

/// From a /proc/PID/status text: (the program's name, its real uid).
pub fn proc_status(text: &str) -> Option<(String, u32)> {
    let name = text.lines().find_map(|l| l.strip_prefix("Name:"))?.trim().to_string();
    let uid = text.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().next()?.parse().ok()?;
    Some((name, uid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_at_login_is_off_until_said() {
        for off in ["", "# code = on\n", "code = off\n", "code = on\ncode = off", "code=ON", "coded = on", "code"] {
            assert!(!login_asks_code(off), "{off:?}");
        }
        for on in ["code = on", "x = 1\r\ncode=on # the phone\r\n", "code = off\ncode = on\n"] {
            assert!(login_asks_code(on), "{on:?}");
        }
    }

    #[test]
    fn the_people_who_can_log_in() {
        let passwd = format!("{PASSWD}nobody:x:65534:65534:nobody:/:/sbin/nologin\nsshd:x:22:22:sshd:/dev/null:/sbin/nologin\nftp:x:1500:1500::/srv:/bin/false\nnoi:x:1002:1002:น้อย:/home/noi:/bin/sh\n");
        let p = people(&passwd, GROUP);
        assert_eq!(p.iter().map(|a| (a.name.as_str(), a.full_name.as_str())).collect::<Vec<_>>(), [("rung", "รุ่ง กิตติคุณ"), ("phai", "phai"), ("noi", "น้อย")]);
    }

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/sh\nbin:x:1:1:bin:/bin:/sbin/nologin\nrung:x:1000:1000:รุ่ง กิตติคุณ:/home/rung:/bin/sh\nphai:x:1001:1001::/home/phai:/bin/sh\n";
    const GROUP: &str = "root:x:0:root\nwheel:x:10:root,rung\naudio:x:18:rung\nvideo:x:27:rung,phai\nrung:x:1000:\nphai:x:1001:\n";

    /// What is done for a person is done with their rights: theirs is written, root's is not, through
    /// a link of theirs neither; the program keeps its own rights after. Run as root (on the VM).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_link_in_a_person_s_home_reaches_nothing_of_root_s() {
        use std::os::unix::fs::{chown, symlink, MetadataExt};
        let dir = std::env::temp_dir().join(format!("phai-as-person-{}", std::process::id()));
        let (home, roots) = (dir.join("home"), dir.join("roots"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&roots).unwrap();
        if chown(&home, Some(1000), Some(1000)).is_err() {
            eprintln!("not root: nothing to try");
            return;
        }
        let a = find(PASSWD, GROUP, "rung").unwrap();
        symlink(&roots, home.join("phai")).unwrap();
        as_person(&a, || std::fs::write(home.join("mine"), "x")).unwrap();
        let m = std::fs::metadata(home.join("mine")).unwrap();
        assert_eq!((m.uid(), m.gid()), (1000, 1000), "theirs with no chown");
        assert!(as_person(&a, || std::fs::write(home.join("phai/look"), "x")).is_err(), "root's folder through their link");
        assert!(std::fs::read_dir(&roots).unwrap().next().is_none());
        assert_eq!(std::fs::metadata(&roots).unwrap().uid(), 0);
        std::fs::write(roots.join("root"), "x").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_person_and_their_groups() {
        let a = find(PASSWD, GROUP, "rung").unwrap();
        assert_eq!((a.uid, a.gid, a.home.as_str(), a.full_name.as_str()), (1000, 1000, "/home/rung", "รุ่ง กิตติคุณ"));
        assert_eq!(a.groups, vec![1000, 10, 18, 27]);
        assert_eq!(a.runtime(), "/run/user/1000");
        assert!(a.env().contains(&("XDG_RUNTIME_DIR".into(), "/run/user/1000".into())));
        assert!(a.env().contains(&("HOME".into(), "/home/rung".into())));
        let p = find(PASSWD, GROUP, "phai").unwrap();
        assert_eq!((p.full_name.as_str(), p.groups.clone()), ("phai", vec![1001, 27]));
    }

    #[test]
    fn office_people_and_the_office() {
        let passwd = "rung:x:1000:1000:รุ่ง:/home/rung:/bin/sh\nsomchai:x:20001:19999:สมชาย:/home/somchai:/bin/sh\nodd:x:20002:1000::/home/odd:/bin/sh\n";
        let group = "office:x:19999:somchai\n";
        assert!(is_office(&find(passwd, group, "somchai").unwrap()));
        assert!(!is_office(&find(passwd, group, "rung").unwrap()));
        assert!(!is_office(&find(passwd, group, "odd").unwrap()), "an office uid without the office's group");
        let key = "ab".repeat(32);
        assert_eq!(office_name(&format!("# phai-link\n{key} phai-server desk-1 10.0.2.2:7419\n")).as_deref(), Some("phai-server"));
        assert_eq!(office_name(&format!("{key} phai-server desk-1\n")).as_deref(), Some("phai-server"));
        assert_eq!(office_name("# nothing\n"), None);
        assert_eq!(office_name("zz phai-server desk-1\n"), None);
        assert_eq!(office_of(&format!("{key} phai-server desk-1 10.0.2.2:7419\n")), Some(("phai-server".into(), "desk-1".into(), Some("10.0.2.2:7419".into()))));
        assert_eq!(office_of(&format!("{key} phai-server desk-1\n")), Some(("phai-server".into(), "desk-1".into(), None)));
    }

    #[test]
    fn the_owner_and_their_hash() {
        let h = "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1";
        let shadow = format!("root:*:20000:0:::::\nrung:{h}:20425:0:99999:7:::\nphai:!:20425:0:99999:7:::\n");
        assert_eq!(shadow_hash(&shadow, "rung"), Some(h));
        assert_eq!(shadow_hash(&shadow, "phai"), None, "a locked account has no password");
        assert_eq!(shadow_hash(&shadow, "root"), None);
        assert_eq!(shadow_hash(&shadow, "run"), None);
        assert!(phai_crypto::shacrypt::verify(b"Hello world!", shadow_hash(&shadow, "rung").unwrap()));
        assert!(is_owner(GROUP, "rung") && !is_owner(GROUP, "phai") && !is_owner(GROUP, "ru"));
    }

    #[test]
    fn processes_by_name_and_owner() {
        let st = "Name:	pipewire
Umask:	0022
State:	S (sleeping)
Uid:	1000	1000	1000	1000
Gid:	1000	1000	1000	1000
";
        assert_eq!(proc_status(st), Some(("pipewire".into(), 1000)));
        assert_eq!(proc_status("Name:	x
"), None);
    }

    #[test]
    fn root_and_strangers_are_nobody() {
        assert_eq!(find(PASSWD, GROUP, "root"), None, "never root");
        assert_eq!(find(PASSWD, GROUP, "run"), None, "a name is matched whole");
        assert_eq!(find("broken:x:1000\n", GROUP, "broken"), None);
    }
}
