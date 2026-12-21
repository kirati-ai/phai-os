//! The wall around a site's process (docs/blueprint.md 6.1, p3), put up by the site itself
//! before its first thread when `phs serve` asks (`PHS_WALL=1`), with phai-os's phai-box:
//!
//! - Landlock: the site reads its own version's folder (so it cannot change its own program
//!   or files) and what a program needs of the system; it writes only `$PHS_DATA`; it can
//!   start no program at all;
//! - seccomp: no `execve`, no ptrace, mount, namespaces, `bpf`, kernel modules or keyrings;
//! - NO_NEW_PRIVS: nothing it starts could gain rights (and it can start nothing);
//! - the network stays open: the site listens on its port and may reach its database.
//!   Where it may connect is narrowed by phai-fw (p5), not here.
//!
//! So a bug no one knows yet that reaches running code has no shell to start, sees no other
//! site's files and cannot change its own. What stands is written to the site's log; a wall
//! that cannot go up (an old kernel, Landlock not in `lsm=`) is said there, never silently.
//! `PHS_WALL=strict` stops the site when any wall is missing.

/// The rules for a site whose version is in `root` and whose data is in `data`.
#[cfg(target_os = "linux")]
pub fn profile(root: &std::path::Path, data: &std::path::Path) -> phai_box::Profile {
    use phai_box::{Access, Rule};
    let r = |p: &str, a| Rule::new(p, a);
    let own = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().into_owned();
    phai_box::Profile {
        rules: vec![
            Rule::new(own(root), Access::Read),
            Rule::new(own(data), Access::All),
            r("/usr", Access::Read),
            r("/lib", Access::Read),
            r("/etc/hosts", Access::Read),
            r("/etc/resolv.conf", Access::Read),
            r("/etc/nsswitch.conf", Access::Read),
            r("/etc/ssl", Access::Read),
            r("/etc/localtime", Access::Read),
            r("/etc/ld-musl-x86_64.path", Access::Read),
            r("/etc/ld-musl-aarch64.path", Access::Read),
            r("/sys/devices/system/cpu", Access::Read),
            r("/sys/fs/cgroup", Access::Read),
            r("/dev/urandom", Access::Read),
            r("/dev/null", Access::All),
            r(&format!("/proc/{}", std::process::id()), Access::Read),
        ],
        network: true,
        programs: false,
    }
}

/// Puts the wall up when asked, and says what stands. Called before the site's first thread.
pub fn enter_if_asked(root: &std::path::Path) {
    let asked = std::env::var("PHS_WALL").unwrap_or_default();
    if asked.is_empty() || asked == "0" {
        return;
    }
    let strict = asked == "strict";
    #[cfg(target_os = "linux")]
    {
        let data = std::env::var_os("PHS_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("data"));
        let _ = std::fs::create_dir_all(&data);
        match phai_box::enter(&profile(root, &data)) {
            Ok(r) => {
                let landlock = r.landlock.map(|a| format!("Landlock ABI {a}")).unwrap_or_else(|| "Landlock ไม่มี / missing".into());
                let seccomp = if r.seccomp { "seccomp" } else { "seccomp ไม่มี / missing" };
                eprintln!("phs: กำแพง / walls: {landlock}, {seccomp}, NO_NEW_PRIVS, รันโปรแกรมอื่นไม่ได้ / no programs");
                for m in &r.missing {
                    if !m.starts_with("namespaces") {
                        eprintln!("phs: กำแพงที่ขาด / a wall missing: {m}");
                    }
                }
                if strict && (r.landlock.is_none() || !r.seccomp) {
                    eprintln!("phs: PHS_WALL=strict: ไม่เริ่มเมื่อกำแพงไม่ครบ / not starting without every wall");
                    std::process::exit(3);
                }
            }
            Err(e) => {
                eprintln!("phs: กำแพงขึ้นไม่ได้เลย / no wall could go up: {e}");
                if strict {
                    std::process::exit(3);
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = root;
        eprintln!("phs: กำแพงของ OS นี้ยังไม่มี (Windows: AppContainer ใน อ2) / no wall on this OS yet");
        if strict {
            std::process::exit(3);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_site_reads_its_own_writes_its_data() {
        let p = profile(std::path::Path::new("/var/lib/phs/run/shop/v7"), std::path::Path::new("/var/lib/phs/data/shop"));
        let at = |path: &str| phai_box::allowed(&p.rules, path);
        assert_eq!(at("/var/lib/phs/run/shop/v7/site"), Some(phai_box::Access::Read), "its program: read, never written");
        assert_eq!(at("/var/lib/phs/data/shop/.sessions/x"), Some(phai_box::Access::All));
        assert_eq!(at("/var/lib/phs/data/blog/x"), None, "another site's data");
        assert_eq!(at("/var/lib/phs/run/blog/v1/site"), None, "another site's program");
        assert_eq!(at("/etc/shadow"), None);
        assert_eq!(at("/bin/sh"), None);
        assert!(!p.programs);
    }
}
