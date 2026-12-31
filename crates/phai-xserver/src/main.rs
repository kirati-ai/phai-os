//! `phai-xserver`: X11 programs on Phai's desktop (docs/x-server.md). It takes the command line
//! phai-display gives Xwayland:
//!
//! ```text
//! phai-xserver :N -rootless -nolisten tcp -listenfd FD [-listenfd FD] -wm FD -initfd FD
//! ```
//!
//! with the Wayland connection in `WAYLAND_SOCKET` (or found by `WAYLAND_DISPLAY`). Without
//! `-listenfd` it listens on `/tmp/.X11-unix/XN` itself. `-displayfd FD` is told the number once
//! programs may come. What it does not know it says and passes over.

#[cfg(target_os = "linux")]
mod sys;
#[cfg(target_os = "linux")]
mod wl;

#[cfg(target_os = "linux")]
fn main() {
    if let Err(e) = linux::run() {
        eprintln!("phai-xserver: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("phai-xserver runs on Linux; the library's tests run here");
}

#[cfg(target_os = "linux")]
mod linux {
    use crate::{sys, wl::Desk};
    use phai_wayland::socket;
    use phai_xserver::Server;
    use std::fs::File;
    use std::io::{self, Write};
    use std::os::fd::{AsRawFd, OwnedFd, RawFd};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::{Duration, Instant};

    /// How long the others wait for the first program (`-initfd`) to come, and for it to go.
    const FIRST_COMES: Duration = Duration::from_secs(3);
    const FIRST_GOES: Duration = Duration::from_secs(15);
    /// Requests are worked on this long before the desktop and the pointer are looked at again.
    const TURN: Duration = Duration::from_millis(8);
    /// And one program's within that.
    const SHARE: Duration = Duration::from_millis(3);

    #[derive(Default)]
    struct Args {
        display: u32,
        listen: Vec<RawFd>,
        wm: Option<RawFd>,
        init: Option<RawFd>,
        told: Option<RawFd>,
    }

    fn args(v: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut a = Args::default();
        let mut v = v.peekable();
        while let Some(w) = v.next() {
            let mut fd = || v.next().and_then(|n| n.parse::<RawFd>().ok()).ok_or_else(|| format!("{w} needs a descriptor's number"));
            match w.as_str() {
                "-listenfd" | "-listen_fd" => a.listen.push(fd()?),
                "-wm" => a.wm = Some(fd()?),
                "-initfd" => a.init = Some(fd()?),
                "-displayfd" => a.told = Some(fd()?),
                "-rootless" | "-core" | "-noreset" | "-shm" => {}
                "-nolisten" | "-listen" | "-auth" | "-verbose" => {
                    v.next();
                }
                _ if w.starts_with(':') => a.display = w[1..].parse().map_err(|_| format!("{w}: not a display's number"))?,
                _ => {
                    eprintln!("phai-xserver: {w}: not known, passed over");
                    // its value, if it has one
                    v.next_if(|n| !n.starts_with(['-', ':']));
                }
            }
        }
        Ok(a)
    }

    /// A program's connection.
    struct Conn {
        sock: UnixStream,
        key: usize,
        /// The one the others wait for.
        first: bool,
        /// A descriptor taken from the server, to go with the next byte.
        fd: Option<File>,
    }

    impl Conn {
        /// What waits for it written, as much as it takes; false when it is gone.
        fn write(&mut self, s: &mut Server) -> bool {
            loop {
                let mut end = s.out(self.key).len();
                if end == 0 {
                    return true;
                }
                if self.fd.is_none() && s.fd_at(self.key) == Some(0) {
                    self.fd = s.out_fd(self.key);
                }
                if let Some(at) = s.fd_at(self.key) {
                    end = end.min(at.max(1));
                }
                let fds: Vec<RawFd> = self.fd.iter().map(|f| f.as_raw_fd()).collect();
                match socket::send(&self.sock, &s.out(self.key)[..end], &fds) {
                    Ok(n) => {
                        self.fd = None;
                        s.wrote(self.key, n);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => return true,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => return false,
                }
            }
        }

        /// What it sent, up to a picture's worth at a time; false when it is gone.
        fn read(&mut self, s: &mut Server, b: &mut [u8]) -> bool {
            for _ in 0..8 {
                let mut fds = vec![];
                let r = socket::recv(&self.sock, b, &mut fds);
                let fds = fds.into_iter().map(sys::came).collect();
                match r {
                    Ok(0) => return false,
                    Ok(n) => {
                        s.feed(self.key, &b[..n], fds);
                        // less than there was room for: no more waits, most likely
                        if n < b.len() / 2 || !s.wants(self.key) {
                            return true;
                        }
                    }
                    Err(e) => return matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted),
                }
            }
            true
        }
    }

    struct Path(Option<String>);
    impl Drop for Path {
        fn drop(&mut self) {
            if let Some(p) = &self.0 {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    pub fn run() -> Result<(), String> {
        let began = Instant::now();
        let a = args(std::env::args().skip(1))?;
        let owned = |fd: RawFd| -> Result<OwnedFd, String> { sys::given(fd).map_err(|e| e.to_string()) };
        let wayland = match std::env::var("WAYLAND_SOCKET") {
            Ok(n) => UnixStream::from(owned(n.parse().map_err(|_| "WAYLAND_SOCKET is not a number")?)?),
            Err(_) => {
                let name = std::env::var("WAYLAND_DISPLAY").unwrap_or("wayland-0".into());
                let p = socket::display_path(&name).ok_or("no XDG_RUNTIME_DIR")?;
                UnixStream::connect(&p).map_err(|e| format!("{}: {e}", p.display()))?
            }
        };
        let mut listeners = vec![];
        for fd in &a.listen {
            listeners.push(UnixListener::from(owned(*fd)?));
        }
        let mut path = Path(None);
        if listeners.is_empty() {
            let p = format!("/tmp/.X11-unix/X{}", a.display);
            let _ = std::fs::create_dir("/tmp/.X11-unix");
            listeners.push(UnixListener::bind(&p).map_err(|e| format!("{p}: {e}"))?);
            path = Path(Some(p));
        }
        let mut first = match a.init {
            Some(fd) => Some(UnixListener::from(owned(fd)?)),
            None => None,
        };
        for l in listeners.iter().chain(&first) {
            l.set_nonblocking(true).map_err(|e| e.to_string())?;
        }
        let wm = a.wm.map(owned).transpose()?;
        let mut told = a.told.map(owned).transpose()?.map(File::from);

        let mut s = Server::new(1024, 768, (270, 203));
        s.tell = std::env::var_os("PHAI_X_TELL").is_some();
        s.sysv = Some(Box::new(sys::Shared));
        let mut desk = Desk::start(wayland, &mut s).map_err(|e| e.to_string())?;
        let mut conns: Vec<Conn> = vec![];
        let join = |s: &mut Server, conns: &mut Vec<Conn>, sock: UnixStream, first: bool| {
            if sock.set_nonblocking(true).is_ok() {
                if let Some(key) = s.connect() {
                    conns.push(Conn { sock, key, first, fd: None });
                }
            }
        };
        if let Some(fd) = wm {
            join(&mut s, &mut conns, UnixStream::from(fd), false);
        }
        // the others wait while the first one is there
        let mut hold = first.is_some().then(|| began + FIRST_COMES);
        let me = sys::me();
        eprintln!("phai-xserver: display :{} ready in {} ms, {} x {}", a.display, began.elapsed().as_millis(), s.w, s.h);
        let mut buf = vec![0; 64 << 10];
        let mut again: Option<Instant> = None;
        loop {
            // ---- wait
            let now = Instant::now();
            if hold.is_some_and(|h| now >= h) {
                (hold, first) = (None, None);
            }
            if hold.is_none() {
                if let Some(mut f) = told.take() {
                    let _ = writeln!(f, "{}", a.display);
                }
            }
            let clock = |s: &mut Server| s.time(began.elapsed().as_millis() as u32);
            clock(&mut s);
            let mut ms = -1i64;
            let mut until = |left: i64| ms = if ms < 0 { left.max(0) } else { ms.min(left.max(0)) };
            if let Some(at) = s.repeat() {
                until(at.wrapping_sub(s.now) as i32 as i64);
            }
            for t in [again, hold].into_iter().flatten() {
                until(t.saturating_duration_since(now).as_millis() as i64 + 1);
            }
            if s.busy() {
                until(0);
            }
            // a program waiting for the server's clock (SYNC's SERVERTIME)
            if s.clocked() {
                until(5);
            }
            let mut fds = vec![sys::pollfd(desk.sock(), sys::IN | if desk.waits() { sys::OUT } else { 0 })];
            let open: &[UnixListener] = if hold.is_none() { &listeners } else { first.as_slice() };
            fds.extend(open.iter().map(|l| sys::pollfd(l, sys::IN)));
            let at = fds.len();
            fds.extend(conns.iter().map(|c| {
                let e = if s.wants(c.key) { sys::IN } else { 0 } | if s.out(c.key).is_empty() { 0 } else { sys::OUT };
                // nothing wanted of it now: not even that it is gone
                sys::PollFd { fd: if e == 0 { -1 } else { c.sock.as_raw_fd() }, events: e, revents: 0 }
            }));
            sys::wait(&mut fds, ms.min(60_000) as i32).map_err(|e| e.to_string())?;
            clock(&mut s);

            // ---- the desktop
            if fds[0].revents & (sys::IN | sys::GONE) != 0 {
                match desk.read(&mut s) {
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                        eprintln!("phai-xserver: the desktop is gone");
                        break;
                    }
                    r => r.map_err(|e| e.to_string())?,
                }
            }

            // ---- the programs
            for (i, c) in conns.iter_mut().enumerate() {
                if fds[at + i].revents & (sys::IN | sys::GONE) != 0 && s.wants(c.key) && !c.read(&mut s, &mut buf) {
                    s.gone(c.key);
                    c.key = 0;
                }
            }
            let mut came = vec![];
            for (i, l) in open.iter().enumerate() {
                if fds[1 + i].revents & sys::IN != 0 {
                    // a few at a time, so that a program that only connects does not hold the rest up
                    came.extend((0..8).map_while(|_| l.accept().ok()).map(|(k, _)| k));
                }
            }
            for k in came {
                // the person's own programs, and root's; no others, whoever can reach the socket
                match phai_sys::peer::uid(&k) {
                    Some(u) if u == me || u == 0 => join(&mut s, &mut conns, k, hold.is_some()),
                    u => eprintln!("phai-xserver: a program of another person ({u:?}) turned away"),
                }
                if hold.is_some() {
                    hold = Some(Instant::now() + FIRST_GOES);
                }
            }
            let turn = Instant::now();
            loop {
                let mut who = (0, turn);
                let mut n = 0u32;
                s.run(|k| {
                    if who.0 != k {
                        who = (k, Instant::now());
                    }
                    n += 1;
                    n % 16 != 0 || who.1.elapsed() < SHARE
                });
                for c in conns.iter_mut().filter(|c| c.key != 0) {
                    if !c.write(&mut s) {
                        s.gone(c.key);
                        c.key = 0;
                    }
                }
                for (k, why) in s.dead() {
                    eprintln!("phai-xserver: program {k} cut off: {why}");
                    s.gone(k);
                    conns.iter_mut().filter(|c| c.key == k).for_each(|c| c.key = 0);
                }
                if !s.busy() || turn.elapsed() >= TURN {
                    break;
                }
            }
            if conns.iter().any(|c| c.key == 0) {
                if conns.iter().any(|c| c.key == 0 && c.first) {
                    (hold, first) = (None, None);
                }
                conns.retain(|c| c.key != 0);
                s.after();
            }

            // ---- shown
            desk.show(&mut s);
            again = desk.point(&s);
            desk.flush().map_err(|e| format!("the desktop: {e}"))?;
        }
        drop(path);
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_command_line() {
            let a = args(":1 -rootless -nolisten tcp -listenfd 4 -listenfd 5 -wm 6 -initfd 7 -terminate 10 -extension GLX -displayfd 9".split(' ').map(String::from)).unwrap();
            assert_eq!((a.display, a.listen, a.wm, a.init, a.told), (1, vec![4, 5], Some(6), Some(7), Some(9)));
            assert!(args(["-wm".to_string()].into_iter()).is_err());
            assert!(args([":x".to_string()].into_iter()).is_err());
        }
    }
}
