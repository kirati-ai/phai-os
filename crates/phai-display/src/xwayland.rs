//! XWayland (ด8): programs that only speak X11 shown on Phai's own Wayland. Alpine's `Xwayland`
//! is the X server (a temporary path, decision 38: one day Phai's own); phai-display gives it its
//! sockets and is its window manager (crates/phai-x11).
//!
//! Started only when needed (it costs memory): phai-display makes the X display's sockets
//! itself, `/tmp/.X11-unix/X<n>` and the abstract `@/tmp/.X11-unix/X<n>`, with the lock file
//! `/tmp/.X<n>-lock`, and waits; the first X program that connects starts Xwayland with those
//! sockets (`-listenfd`), the program's connection still waiting in them. Xwayland is a Wayland
//! client of phai-display through a socket pair (`WAYLAND_SOCKET`), and a second pair is the
//! window manager's X connection (`-wm`). phai-display ends it [`IDLE`] after its last X program
//! has gone, counting the server's clients with X-Resource (XResQueryClients) every 2 s: Xwayland's
//! own `-terminate` (with or without a delay) never acts while its window manager is connected
//! (seen on Xwayland 24.1, 2026-12-12). Then the sockets wait again; a program opened again within
//! [`IDLE`] finds it still there. A program with no window (a clipboard tool) is a client too, so it
//! is never cut off.
//!
//! What if: another X server holds :0 (its lock names a live process): the next free display is
//! taken, up to :32; /tmp/.X11-unix is missing or not 1777: made so; a stale lock (its process
//! gone) or socket file: removed; Xwayland is not installed: the sockets are closed and programs
//! are told no display (they fail at once rather than hang), said once in the log; Xwayland dies
//! at start or crashes: its socket pairs close, phai-display drops the client and the window
//! manager, and the sockets wait again (a crash loop is stopped after 5 starts within a minute).

#[cfg(target_os = "linux")]
mod imp {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::{Duration, Instant};

    /// The X display's sockets, made and waited on.
    pub struct Sockets {
        pub display: u32,
        pub path: UnixListener,
        pub abstract_: Option<UnixListener>,
        lock: String,
        file: String,
    }

    impl Drop for Sockets {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.file);
            let _ = std::fs::remove_file(&self.lock);
        }
    }

    fn alive(pid: i32) -> bool {
        pid > 0 && std::path::Path::new(&format!("/proc/{pid}")).exists()
    }

    /// How long ago the file was written, and how long the machine has been on.
    fn ages(lock: &str) -> (Option<Duration>, Option<Duration>) {
        let age = std::fs::metadata(lock).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let up = std::fs::read_to_string("/proc/uptime").ok().and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok());
        (age, up.and_then(|s| Duration::try_from_secs_f64(s).ok()))
    }

    /// The first free display from :0 (a live lock or a socket that answers is someone's).
    pub fn bind() -> std::io::Result<Sockets> {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::fs::PermissionsExt;
        let dir = "/tmp/.X11-unix";
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o1777));
        let mut last = std::io::Error::other("no free X display");
        for n in 0..32u32 {
            let lock = format!("/tmp/.X{n}-lock");
            let file = format!("{dir}/X{n}");
            if let Ok(t) = std::fs::read_to_string(&lock) {
                let (age, up) = ages(&lock);
                if t.trim().parse::<i32>().is_ok_and(|pid| super::held(pid, std::process::id(), alive(pid), age, up)) {
                    continue;
                }
                let _ = std::fs::remove_file(&lock);
            }
            if UnixStream::connect(&file).is_ok() {
                continue;
            }
            let _ = std::fs::remove_file(&file);
            // the lock first, made only if none is there (O_EXCL), with our pid as X writes it
            let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&lock).and_then(|mut f| {
                use std::io::Write;
                write!(f, "{:>10}\n", std::process::id())
            });
            if let Err(e) = made {
                last = e;
                continue;
            }
            let _ = std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o444));
            let path = match UnixListener::bind(&file) {
                Ok(l) => l,
                Err(e) => {
                    let _ = std::fs::remove_file(&lock);
                    last = e;
                    continue;
                }
            };
            // every person's programs may connect (the X server itself decides who may)
            let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o777));
            let abstract_ = std::os::unix::net::SocketAddr::from_abstract_name(file.as_bytes()).and_then(|a| UnixListener::bind_addr(&a)).ok();
            for l in std::iter::once(&path).chain(abstract_.as_ref()) {
                let _ = l.set_nonblocking(true);
            }
            return Ok(Sockets { display: n, path, abstract_, lock, file });
        }
        Err(last)
    }

    /// Xwayland started: its Wayland end (for phai-display's clients) and its window manager's
    /// X connection.
    pub struct Started {
        pub child: std::process::Child,
        pub wayland: UnixStream,
        pub wm: UnixStream,
        pub at: Instant,
        /// Xwayland's socket for initialization clients (`-initfd`, held by Xwayland) and its
        /// address: a connection there, kept until the window manager and the clipboard are
        /// ready, holds X programs back until then (None: Xwayland started without it)
        pub init: Option<(UnixListener, std::os::unix::net::SocketAddr)>,
    }

    extern "C" {
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    }

    /// A descriptor kept open across exec (FD_CLOEXEC off: F_SETFD 2).
    fn inherit(fd: RawFd) {
        // SAFETY: fcntl(2) on a descriptor we own.
        unsafe { fcntl(fd, 2, 0) };
    }

    /// Xwayland on `s`'s display, run by `cmd` (phai-display's way of starting a program as the
    /// person). The listeners are lent (duplicated into the child), never given away: phai-display
    /// keeps them to wait again after Xwayland ends.
    pub fn start(s: &Sockets, mut cmd: std::process::Command) -> std::io::Result<Started> {
        use std::os::unix::process::CommandExt;
        let (wl_ours, wl_theirs) = UnixStream::pair()?;
        let (wm_ours, wm_theirs) = UnixStream::pair()?;
        let lend: Vec<RawFd> = std::iter::once(s.path.as_raw_fd()).chain(s.abstract_.as_ref().map(|l| l.as_raw_fd())).collect();
        let (wl_fd, wm_fd) = (wl_theirs.as_raw_fd(), wm_theirs.as_raw_fd());
        cmd.arg(format!(":{}", s.display)).args(["-rootless", "-nolisten", "tcp"]);
        for fd in &lend {
            cmd.args(["-listenfd", &fd.to_string()]);
        }
        cmd.args(["-wm", &wm_fd.to_string()]).env("WAYLAND_SOCKET", wl_fd.to_string()).env_remove("WAYLAND_DISPLAY").env_remove("DISPLAY");
        // an abstract socket only this display knows (no file left behind)
        let init = {
            use std::os::linux::net::SocketAddrExt;
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let name = format!("phai-x-init-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes()).and_then(|a| UnixListener::bind_addr(&a).map(|l| (l, a))).ok()
        };
        if let Some((l, _)) = &init {
            cmd.args(["-initfd", &l.as_raw_fd().to_string()]);
        }
        let keep: Vec<RawFd> = lend.iter().copied().chain([wl_fd, wm_fd]).chain(init.as_ref().map(|i| i.0.as_raw_fd())).collect();
        // SAFETY: between fork and exec only fcntl runs, async-signal-safe.
        unsafe {
            cmd.pre_exec(move || {
                for fd in &keep {
                    inherit(*fd);
                }
                Ok(())
            });
        }
        let child = cmd.spawn()?;
        drop((wl_theirs, wm_theirs));
        let _ = wl_ours.set_nonblocking(true);
        Ok(Started { child, wayland: wl_ours, wm: wm_ours, at: Instant::now(), init })
    }

    /// Someone is waiting on the display's sockets (an X program connecting).
    pub fn knocked(s: &Sockets) -> Vec<RawFd> {
        std::iter::once(s.path.as_raw_fd()).chain(s.abstract_.as_ref().map(|l| l.as_raw_fd())).collect()
    }

    /// A descriptor's owned form, for tests.
    pub fn own(fd: RawFd) -> OwnedFd {
        // SAFETY: the caller gives a descriptor it owns and no longer uses.
        unsafe { OwnedFd::from_raw_fd(fd) }
    }
}

#[cfg(target_os = "linux")]
pub use imp::*;

/// Whether an X display's lock file still holds it: `pid` the process it names, `own` ours, `alive` whether there is such
/// a process, `age` since the lock was made, `up` since the machine started. /tmp is kept over a restart and process
/// numbers come again: a lock older than the machine's start, or with our own number, was left by an earlier one (each
/// start took the next display, and after 32 no X program had any; seen 2026-12-30).
#[cfg(any(target_os = "linux", test))]
fn held(pid: i32, own: u32, alive: bool, age: Option<std::time::Duration>, up: Option<std::time::Duration>) -> bool {
    alive && pid as u32 != own && !matches!((age, up), (Some(a), Some(u)) if a > u)
}

/// How long Xwayland is kept with no X program before it is ended (it costs memory).
pub const IDLE: std::time::Duration = std::time::Duration::from_secs(10);

/// How often the X server's clients are counted.
pub const COUNT_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// The X programs among the server's clients (XResQueryClients' resource-id bases): all but the
/// server's own (base 0) and the window manager's (`ours`).
pub fn programs(bases: &[u32], ours: u32) -> usize {
    bases.iter().filter(|b| **b != 0 && **b != ours).count()
}

/// Whether Xwayland has had no X program for long enough to end it: `programs` the count, `since`
/// when it last fell to none.
pub fn idle_enough(programs: usize, since: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    programs == 0 && since.is_some_and(|t| now.duration_since(t) >= IDLE)
}

/// Starts within a minute that make a crash loop: no more starts until the person opens an X
/// program again a minute later.
pub const MOST_STARTS: usize = 5;

/// Whether another start may be made, given when the last ones were (newest last).
pub fn may_start(starts: &[std::time::Instant], now: std::time::Instant) -> bool {
    starts.iter().filter(|t| now.duration_since(**t) < std::time::Duration::from_secs(60)).count() < MOST_STARTS
}

/// The first id of the toplevels phai-display makes up for X windows (Wayland's own object ids
/// are below 0xFF000000 for the client's and from it for the server's; these never meet theirs).
pub const X_TOPLEVEL: u32 = 0xE000_0000;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_lock_from_before_the_machine_started_holds_nothing() {
        let s = |n| Some(Duration::from_secs(n));
        assert!(held(500, 137, true, s(60), s(600)), "another X server that runs");
        assert!(!held(500, 137, false, s(60), s(600)), "its process has gone");
        // phai-display has the same process number at every start of the machine
        assert!(!held(137, 137, true, s(60), s(600)));
        assert!(!held(500, 137, true, s(90_000), s(20)), "another program has that number now");
        assert!(held(500, 137, true, None, s(20)) && held(500, 137, true, s(60), None), "not known: left alone");
    }

    #[test]
    fn ended_only_when_idle_long_enough() {
        let now = Instant::now();
        assert!(idle_enough(0, Some(now - IDLE), now));
        assert!(!idle_enough(0, Some(now - Duration::from_secs(9)), now));
        assert!(!idle_enough(1, Some(now - Duration::from_secs(60)), now), "a program is still connected");
        assert!(!idle_enough(0, None, now));
        // Xwayland 24.1's answer with no program: the server itself and the window manager
        assert_eq!(programs(&[0, 0x0040_0000], 0x0040_0000), 0);
        assert_eq!(programs(&[0, 0x0020_0000, 0x0040_0000], 0x0040_0000), 1);
    }

    #[test]
    fn a_crash_loop_is_stopped() {
        let now = Instant::now();
        let some: Vec<Instant> = (0..4).map(|i| now - Duration::from_secs(i * 10)).collect();
        assert!(may_start(&some, now));
        let more: Vec<Instant> = (0..5).map(|i| now - Duration::from_secs(i * 10)).collect();
        assert!(!may_start(&more, now));
        let old: Vec<Instant> = (0..9).map(|i| now - Duration::from_secs(61 + i)).collect();
        assert!(may_start(&old, now), "a minute later it may start again");
    }
}
