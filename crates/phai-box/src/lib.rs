//! phai-box: a wall around a process that runs what it does not trust (docs/blueprint.md 2.9;
//! Phai Browser's docs/security.md ส2). One crate for every Phai program that needs it:
//! สะพานไผ่'s boxes (phai-win), Phai Browser's site processes, Studio's `browser` control.
//!
//! The walls, each from the kernel's own documentation, each standing when another is missing:
//! - Landlock (`landlock`): which paths may be read, written or run; with ABI 4 no TCP, with
//!   ABI 6 no signals outside the wall;
//! - seccomp-bpf (`seccomp`): system calls refused (the kernel's state, other processes,
//!   mounts, namespaces, programs, internet sockets);
//! - namespaces (`ns`): no network of the machine's, no IPC of other programs';
//! - NO_NEW_PRIVS: nothing it runs gains rights (a set-uid program stays the person's).
//!
//! What if the kernel lacks one (an old kernel, Landlock not in `lsm=`, user namespaces turned
//! off)? The others still go up, and the [`Report`] says what stands, so the caller decides
//! (Phai Browser runs, and says so in its settings page; a test fails).

pub mod room;
pub mod rules;
pub mod seccomp;
#[cfg(target_os = "linux")]
pub mod landlock;
#[cfg(target_os = "linux")]
pub mod ns;
#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
pub mod container;
#[cfg(windows)]
pub mod tries;

pub use room::{Room, Shown};
pub use rules::{allowed, Access, Rule};

/// What a walled process may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The paths it may reach, and how; every other path is refused.
    pub rules: Vec<Rule>,
    /// Whether it may use the network itself (a site's process may not: its parent fetches).
    pub network: bool,
    /// Whether it may start programs.
    pub programs: bool,
}

impl Profile {
    /// A web site's process (Phai Browser's ส2): it reads the system's libraries, fonts and its
    /// own `/proc` entry, writes only to `/dev/null` and shared memory (`/dev/shm`, for its
    /// channel to the browser), reaches no network, starts no program, and sees no other
    /// process and none of the person's files. `own_proc` is `/proc/<its pid>`.
    pub fn site(own_proc: &str) -> Profile {
        Profile::site_in(own_proc, "/dev/shm")
    }

    /// As [`Profile::site`], with shared memory only at `shm` (a folder of this site's own under
    /// /dev/shm, or one memory file): one site's process then cannot open another's channel to
    /// the browser (the audit of 2026-12-10, MEDIUM-10; `site` keeps the whole of /dev/shm for
    /// the callers that still put their channel there: Phai Browser's ส2, until it moves).
    pub fn site_in(own_proc: &str, shm: &str) -> Profile {
        let r = |p: &str, a| Rule::new(p, a);
        Profile {
            rules: vec![
                r("/usr", Access::Read),
                r("/lib", Access::Read),
                r("/etc/fonts", Access::Read),
                r("/etc/localtime", Access::Read),
                r("/etc/ld-musl-x86_64.path", Access::Read),
                r("/etc/ld-musl-aarch64.path", Access::Read),
                r("/sys/devices/system/cpu", Access::Read),
                r("/dev/urandom", Access::Read),
                r("/dev/null", Access::All),
                r(shm, Access::All),
                r(own_proc, Access::Read),
            ],
            network: false,
            programs: false,
        }
    }
}

/// Which walls stand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Landlock's ABI, when its wall stands.
    pub landlock: Option<i64>,
    /// Whether the system calls are filtered.
    pub seccomp: bool,
    /// Whether the process is in namespaces of its own (no network of the machine's).
    pub namespaces: bool,
    /// Why a wall is missing, one line each.
    pub missing: Vec<String>,
}

impl Report {
    /// Every wall stands.
    pub fn whole(&self) -> bool {
        self.landlock.is_some() && self.seccomp && self.namespaces
    }
}

/// Walls this process in, for the rest of its life: namespaces first (while it has one thread:
/// call this first thing in `main`), then NO_NEW_PRIVS and Landlock, then the system call filter
/// last (it refuses `unshare`, which the namespaces need). Err only when nothing could stand
/// (no NO_NEW_PRIVS: neither Landlock nor seccomp can go up without it).
#[cfg(target_os = "linux")]
pub fn enter(profile: &Profile) -> Result<Report, String> {
    let mut report = Report::default();
    if !profile.network {
        match ns::alone() {
            Ok(()) => report.namespaces = true,
            Err(e) => report.missing.push(format!("namespaces: {e}")),
        }
    } else {
        report.namespaces = true;
    }
    match landlock::Wall::with(&profile.rules, !profile.network, true) {
        Ok(wall) => match wall.restrict_self() {
            Ok(()) => report.landlock = Some(wall.abi as i64),
            Err(e) => report.missing.push(format!("landlock: {e}")),
        },
        Err(e) => {
            report.missing.push(format!("landlock: {e}"));
            set_no_new_privs()?;
        }
    }
    match seccomp::Arch::this() {
        Some(arch) => {
            let prog = seccomp::program(arch, seccomp::Deny { programs: !profile.programs, network: !profile.network });
            match seccomp::install(&prog) {
                Ok(()) => report.seccomp = true,
                Err(e) => report.missing.push(e),
            }
        }
        None => report.missing.push("seccomp: no filter for this architecture".into()),
    }
    Ok(report)
}

/// Windows (Phai Browser's ส3): the walls a process can put up around itself (`windows`). The
/// paths, the network and other processes are walled by the AppContainer it was started in
/// ([`container::Container::spawn`]); started outside one, the report says they are not.
/// `seccomp` here means the job object and the mitigation policies stand.
#[cfg(windows)]
pub fn enter(profile: &Profile) -> Result<Report, String> {
    let memory = windows_memory_limit();
    let w = windows::enter(profile.programs, memory);
    let mut report = Report { seccomp: w.job && w.mitigations.len() == 3, missing: w.missing, ..Report::default() };
    if !windows::in_container() {
        report.missing.push("paths, network, other processes: not started in an AppContainer".into());
    }
    Ok(report)
}

/// Half the machine's memory, at least 1 GB: what one walled process may commit.
#[cfg(windows)]
fn windows_memory_limit() -> usize {
    #[repr(C)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total_phys: u64,
        rest: [u64; 6],
    }
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    }
    let mut s = MemoryStatus { length: std::mem::size_of::<MemoryStatus>() as u32, load: 0, total_phys: 0, rest: [0; 6] };
    // SAFETY: a struct of the size it says
    let total = if unsafe { GlobalMemoryStatusEx(&mut s) } != 0 { s.total_phys } else { 0 };
    ((total / 2).max(1 << 30)) as usize
}

#[cfg(target_os = "linux")]
fn set_no_new_privs() -> Result<(), String> {
    extern "C" {
        fn prctl(option: i32, ...) -> i32;
    }
    // SAFETY: a plain system call on this process
    if unsafe { prctl(38, 1 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong) } != 0 {
        return Err(format!("no_new_privs: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// What this process starts, and what that starts in its turn, stays its own to wait for when the one between ends (prctl(2) PR_SET_CHILD_SUBREAPER):
/// a program that goes on behind its first process is not taken for ended. `others` says whether any is left.
#[cfg(target_os = "linux")]
pub fn adopt() {
    extern "C" {
        fn prctl(option: i32, ...) -> i32;
    }
    // SAFETY: a plain system call on this process; where it is refused, only the first process is waited for
    unsafe { prctl(36, 1 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong) };
}

/// Takes in those of this process's children that have ended, and says whether one still runs. Not while a `Child` is yet to be waited for.
#[cfg(target_os = "linux")]
pub fn others() -> bool {
    extern "C" {
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }
    loop {
        let mut status = 0;
        // SAFETY: waitpid(2) writes one int; WNOHANG (1), it does not wait
        match unsafe { waitpid(-1, &mut status, 1) } {
            0 => return true,
            n if n > 0 => {}
            _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MEDIUM-10: a site given its own shared memory reaches no other site's.
    #[test]
    fn a_site_in_its_own_shared_memory() {
        let p = Profile::site_in("/proc/4242", "/dev/shm/phai-site-4242");
        let at = |path: &str| allowed(&p.rules, path);
        assert_eq!(at("/dev/shm/phai-site-4242/channel"), Some(Access::All));
        assert_eq!(at("/dev/shm/phai-site-4343/channel"), None, "another site's");
        assert_eq!(at("/dev/shm/ipc-1"), None);
        assert_eq!(at("/usr/lib/libc.so"), Some(Access::Read), "the rest as site()");
    }

    #[test]
    fn a_site_reads_the_system_and_nothing_of_the_person() {
        let p = Profile::site("/proc/4242");
        let at = |path: &str| allowed(&p.rules, path);
        assert_eq!(at("/usr/share/fonts/noto/NotoSansThai.ttf"), Some(Access::Read));
        assert_eq!(at("/etc/fonts/fonts.conf"), Some(Access::Read));
        assert_eq!(at("/proc/4242/status"), Some(Access::Read), "its own /proc");
        assert_eq!(at("/dev/shm/ipc-1"), Some(Access::All));
        assert_eq!(at("/etc/passwd"), None);
        assert_eq!(at("/etc/shadow"), None);
        assert_eq!(at("/home/rung/Documents/a.odt"), None);
        assert_eq!(at("/root"), None);
        assert_eq!(at("/proc/1/cmdline"), None, "no other process");
        assert_eq!(at("/proc"), None, "the list of processes");
        assert_eq!(at("/tmp/x"), None);
        assert_eq!(at("/usr/bin/sh"), Some(Access::Read), "read, never run");
        assert!(!p.network && !p.programs);
    }
}
