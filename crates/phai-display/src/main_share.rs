// ให้คนอื่นเข้ามาช่วยเครื่องนี้ (docs/share.md): the socket, the screen and the desktop's side of crate::share,
// included into main.rs's `mod desk` (it reaches Desk's own fields). The rules themselves, and their tests, are
// in share.rs; this file only joins them to the machine: SO_PEERCRED, /proc/PID/exe, the files, the canvas.

use phai_display::share::{self as share, Inject, Why};

/// The listening socket for the person logged in (whose uid), the one session, the switch as last read.
#[derive(Default)]
struct ShareHub {
    listener: Option<(UnixListener, u32)>,
    share: share::Share<UnixStream>,
    allow: share::Allow,
    allow_read: Option<Instant>,
}

/// The program at the other end: its pid and uid (SO_PEERCRED), its file (/proc/PID/exe).
fn share_peer(s: &UnixStream) -> share::Peer {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, val: *mut u8, len: *mut u32) -> i32;
    }
    let mut cred = [0u32; 3];
    let mut len = 12u32;
    // SAFETY: `cred` is 12 bytes and `len` says so; the kernel writes at most that.
    let r = unsafe { getsockopt(s.as_raw_fd(), 1, 17, cred.as_mut_ptr() as *mut u8, &mut len) };
    if r != 0 || len != 12 {
        return share::Peer { uid: None, exe: None };
    }
    let exe = std::fs::read_link(format!("/proc/{}/exe", cred[0])).ok().map(|p| p.to_string_lossy().into_owned());
    share::Peer { uid: Some(cred[1]), exe }
}

/// A session's line added to the log; the log moved to `.old` past its size (one kept).
fn share_log(line: &str) {
    use std::io::Write;
    if std::fs::metadata(share::LOG_FILE).is_ok_and(|m| m.len() > share::LOG_MAX) {
        let _ = std::fs::rename(share::LOG_FILE, format!("{}.old", share::LOG_FILE));
    }
    let f = std::fs::OpenOptions::new().create(true).append(true).open(share::LOG_FILE);
    if let Ok(mut f) = f {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
        let _ = writeln!(f, "{line}");
    }
    eprintln!("phai-display: remote help: {line}");
}

impl Desk {
    fn share_person(&self) -> Option<share::Person> {
        self.person.as_ref().filter(|_| !self.live).map(|a| share::Person { uid: a.uid, login: a.name.clone() })
    }

    /// The socket for the person logged in: made at their login (theirs alone, 0600, linked from their
    /// runtime folder as phai-ask is), taken away when they leave.
    fn share_socket(&mut self) {
        use std::os::unix::fs::{chown, PermissionsExt};
        let me = self.person.as_ref().filter(|_| !self.live).map(|a| (a.uid, a.gid, a.runtime()));
        let path = format!("{}/{}", self.runtime, share::SOCKET);
        match (&self.share.listener, &me) {
            (Some((_, uid)), Some((u, _, _))) if uid == u => return,
            (None, None) => return,
            _ => {}
        }
        if self.share.listener.take().is_some() {
            let _ = std::fs::remove_file(&path);
        }
        let Some((uid, gid, rt)) = me else { return };
        let _ = std::fs::remove_file(&path);
        let Ok(l) = UnixListener::bind(&path).map_err(|e| eprintln!("phai-display: {path}: {e}")) else { return };
        let _ = l.set_nonblocking(true);
        let _ = chown(&path, Some(uid), Some(gid));
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let link = format!("{rt}/{}", share::LINK);
        let _ = std::fs::remove_file(&link);
        let _ = std::os::unix::fs::symlink(&path, &link);
        self.share.listener = Some((l, uid));
    }

    /// What poll waits on for it: the socket, the session's connection (and its writing while bytes wait).
    fn share_fds(&self) -> Vec<(RawFd, i16)> {
        let mut v = vec![];
        if let Some((l, _)) = &self.share.listener {
            v.push((l.as_raw_fd(), 1));
        }
        if let Some((_, c)) = &self.share.share.on {
            v.push((c.stream.as_raw_fd(), if self.share.share.wants_write() { 1 | 4 } else { 1 }));
        }
        v
    }

    /// poll's wait, no longer than the next update is due.
    fn share_timeout(&self, timeout: i32) -> i32 {
        match self.share.share.next_due(Instant::now()) {
            Some(d) => (d.as_millis() as i32).min(if timeout < 0 { i32::MAX } else { timeout }),
            None => timeout,
        }
    }

    /// A turn: the switch read (every second while it matters), knocks answered, what the program sent
    /// done, the session ended by the rules.
    fn share_tick(&mut self) {
        self.share_socket();
        let now = Instant::now();
        let unix = now_unix().max(0) as u64;
        let person = self.share_person();
        let busy = self.share.share.busy();
        if (self.share.listener.is_some() || busy) && self.share.allow_read.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1)) {
            self.share.allow = share::Allow::parse(&std::fs::read_to_string(share::ALLOW_FILE).unwrap_or_default());
            self.share.allow_read = Some(now);
        }
        let mut knocks = vec![];
        if let Some((l, _)) = &self.share.listener {
            while let Ok((s, _)) = l.accept() {
                knocks.push(s);
                if knocks.len() >= 8 {
                    break;
                }
            }
        }
        for mut s in knocks {
            // the switch read now, not a second ago: turned on just before
            self.share.allow = share::Allow::parse(&std::fs::read_to_string(share::ALLOW_FILE).unwrap_or_default());
            let peer = share_peer(&s);
            match share::admit(&peer, person.as_ref(), &self.share.allow, self.share.share.busy()) {
                Ok(()) => {
                    let _ = s.set_nonblocking(true);
                    let (w, h) = (self.canvas.w as u32, self.canvas.h as u32);
                    self.share.share.begin(s, now, unix, (w, h));
                    eprintln!("phai-display: remote help: the agent came");
                }
                Err(why) => {
                    use std::io::Write;
                    let _ = s.set_write_timeout(Some(Duration::from_millis(100)));
                    let _ = s.write_all(&share::FromDisplay::Denied(why).encode());
                    eprintln!("phai-display: remote help: refused ({}; uid {:?}, {:?})", why.word(), peer.uid, peer.exe);
                }
            }
        }
        // another person in the session: the one before's ends with them
        let session_uid = self.share.listener.as_ref().map(|(_, u)| *u);
        let p = if person.as_ref().map(|p| p.uid) == session_uid { person } else { None };
        let t = self.share.share.turn(now, unix, p.as_ref(), &self.share.allow);
        self.share_done(t);
    }

    /// What a turn or a stop came to: its keys into the desktop, its line in the log, the bar drawn again.
    fn share_done(&mut self, t: share::Turn) {
        if !t.inject.is_empty() {
            self.share_inject(&t.inject);
        }
        if let Some((_, line)) = &t.ended {
            share_log(line);
        }
        if t.redraw {
            self.full = true;
        }
    }

    /// Ended by the person (หยุด, Win+Esc).
    fn share_stop(&mut self, why: Why) {
        let t = self.share.share.end(why, Instant::now(), now_unix().max(0) as u64);
        self.share_done(t);
    }

    /// The program's mouse and keys through the very path of a mouse and keyboard at the machine: the lock
    /// screen's password is checked as for anyone; the idle lock is not held off by them.
    fn share_inject(&mut self, inj: &[Inject]) {
        let idle = self.last_input;
        let (cw, ch) = (self.canvas.w as i32, self.canvas.h as i32);
        let ev = |kind: u16, code: u16, value: i32| evdev::Event { kind, code, value };
        self.from_afar = true;
        for i in inj {
            match *i {
                Inject::Move { x, y } => {
                    let k = Kind::Absolute { x: (0, cw - 1), y: (0, ch - 1) };
                    self.input(k, ev(EV_ABS, ABS_X, x as i32));
                    self.input(k, ev(EV_ABS, ABS_Y, y as i32));
                    self.input(k, ev(EV_SYN, 0, 0));
                }
                Inject::Button { code, down } => self.input(Kind::Mouse, ev(EV_KEY, code, i32::from(down))),
                Inject::Wheel(steps) => self.input(Kind::Mouse, ev(EV_REL, REL_WHEEL, -steps)),
                Inject::Key { code, value } => self.input(Kind::Keyboard, ev(EV_KEY, code, value)),
            }
        }
        self.from_afar = false;
        self.last_input = idle;
    }

    /// The screen's update to the program, when due (after a frame is drawn).
    fn share_send(&mut self) {
        if self.share.share.busy() {
            let (w, h) = (self.canvas.w, self.canvas.h);
            self.share.share.send(Instant::now(), &self.canvas.px, w, h);
        }
    }

    /// The part of the screen just shown, in its pixels.
    fn share_damage(&mut self, r: Rect) {
        if self.share.share.busy() && !r.is_empty() {
            self.share.share.damage(share::PRect::new(r.x.max(0) as u32, r.y.max(0) as u32, r.w.max(0) as u32, r.h.max(0) as u32));
        }
    }

    /// The person's own keys and presses first: Win+Esc ends it at once; a press on the bar is the bar's
    /// (หยุด ends it). True when taken.
    fn share_input(&mut self, e: &evdev::Event) -> bool {
        let Some(bar) = self.share.share.bar(shell::zone_offset(now_unix()) as i64 / 60) else { return false };
        if e.kind == EV_KEY && e.code == phai_input::KEY_ESC && e.value == 1 && self.kb.meta {
            self.share_stop(Why::Hotkey);
            return true;
        }
        if e.kind == EV_KEY && (0x110..0x118).contains(&e.code) {
            match phai_display::share_bar::hit(self.w(), &bar, self.ptr.0 as i32, self.ptr.1 as i32) {
                Some(true) if e.value == 1 => self.share_stop(Why::Stopped),
                Some(_) => {}
                None => return false,
            }
            return true;
        }
        false
    }

    /// The bar over everything drawn (the lock screen too), and the pointer over it.
    fn share_overlay(&mut self, cur: Option<&phai_display::cursor::Cursor>) {
        let Some(bar) = self.share.share.bar(shell::zone_offset(now_unix()) as i64 / 60) else { return };
        let (w, px, py) = (self.w(), self.ptr.0 as i32, self.ptr.1 as i32);
        let Desk { canvas, look, .. } = self;
        phai_display::share_bar::draw(&mut shell::Surface { c: canvas, look }, w, &bar);
        shell::draw_cursor(canvas, cur, px, py);
    }
}
