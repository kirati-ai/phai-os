//! `phai-display`: Phai's display server on Linux (desktop/docs/plan.md stages 2, 3, 6). It takes
//! the screen through DRM/KMS, listens for Wayland programs at `$XDG_RUNTIME_DIR/wayland-0`, reads
//! keyboards and mice from /dev/input, and draws the desktop: the bamboo grove, glass windows that
//! move, close, maximize, minimize and grow, the taskbar, the start menu that searches in Thai, and
//! Thai time. Run as root on a text console (it needs the DRM master and the input devices).
//!
//!   phai-display [--card /dev/dri/card0] [--run PROGRAM]... [--seconds N]

#[cfg(not(unix))]
fn main() {
    eprintln!("phai-display runs on Linux");
}

#[cfg(unix)]
fn main() {
    desk::run();
}

#[cfg(unix)]
mod desk {
    use phai_display::canvas::{Canvas, Rect};
    use phai_display::shell::{self, Look, Part, Scene, When, WinView, APPS, BOTTOM, MENUBAR_H, TITLE_H};
    use phai_input::evdev::{self, Device, Kind, ABS_X, ABS_Y, EV_ABS, EV_KEY, EV_REL, EV_SYN, REL_WHEEL, REL_X, REL_Y};
    use phai_input::{Keyboard, Press};
    use phai_wayland::server::{Ask, Client, Screen as WlScreen};
    use std::collections::HashMap;
    use std::os::unix::io::{AsRawFd, RawFd};
    use std::os::unix::net::UnixListener;
    use std::process::Child;
    use std::time::{Duration, Instant};

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    extern "C" {
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
    }

    type Key = (u64, u32);

    struct Win {
        client: u64,
        toplevel: u32,
        surface: u32,
        x: i32,
        y: i32,
        minimized: bool,
        /// Where it was before it was maximized.
        saved: Option<Rect>,
        placed: bool,
        /// Where it was drawn last, its shadow too.
        last: Rect,
    }

    enum Drag {
        Move { key: Key, dx: i32, dy: i32 },
        Resize { key: Key, x0: i32, y0: i32, w0: i32, h0: i32, last: Instant },
    }

    /// Where a click lands.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Hit {
        MenuRow(usize),
        MenuPower,
        MenuPanel,
        Start,
        DockApp(usize),
        DockWin(usize),
        Dock,
        Lang,
        Bar,
        Win(usize, Part),
        Desktop,
    }

    const ABOUT: u64 = 0;

    struct Desk {
        screen: phai_drm::card::Screen,
        canvas: Canvas,
        look: Look,
        clients: HashMap<u64, Client>,
        next_client: u64,
        wins: Vec<Win>,
        focus: Option<Key>,
        kb: Keyboard,
        devices: Vec<Device>,
        ptr: (f64, f64),
        drawn_ptr: (i32, i32),
        drag: Option<Drag>,
        menu: Option<(String, usize)>,
        toast: Option<(String, Instant)>,
        pointer_in: Option<(u64, u32)>,
        full: bool,
        damage: Rect,
        last_click: (Instant, i32, i32),
        children: Vec<Child>,
        runtime: String,
        keymap: (RawFd, u32),
        about: Vec<String>,
        frames: u64,
        draw_ms: f64,
        last_draw: Instant,
        minute: u32,
        quit: bool,
    }

    fn now_unix() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }

    pub fn run() {
        let args: Vec<String> = std::env::args().collect();
        let mut card = "/dev/dri/card0".to_string();
        let mut run = Vec::new();
        let mut seconds = 0u64;
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--card" => card = args.get(i + 1).cloned().unwrap_or(card),
                "--run" => run.push(args.get(i + 1).cloned().unwrap_or_default()),
                "--seconds" => seconds = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(0),
                other => {
                    eprintln!("phai-display: unknown option {other}");
                    std::process::exit(2);
                }
            }
            i += 2;
        }
        let t0 = Instant::now();
        let screen = match phai_drm::card::Screen::open(&card) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("phai-display: {card}: {e}");
                std::process::exit(1);
            }
        };
        let (w, h) = (screen.width, screen.height);
        eprintln!("phai-display: screen {w}x{h} ({}) on {card}", String::from_utf8_lossy(&screen.mode.name).trim_end_matches('\0'));
        let look = phai_display::look(w, h);
        eprintln!("phai-display: wallpaper and fonts ready in {} ms", t0.elapsed().as_millis());
        let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/phai-display".into());
        let _ = std::fs::create_dir_all(&runtime);
        let _ = std::fs::set_permissions(&runtime, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let sock = format!("{runtime}/wayland-0");
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).expect("the Wayland socket");
        listener.set_nonblocking(true).expect("non-blocking");
        let km = phai_input::xkb::keymap(&phai_input::KEDMANEE);
        let kfd = phai_wayland::server::memory_file("phai-keymap", km.as_bytes()).expect("the keymap file");
        let mut d = Desk {
            screen,
            canvas: Canvas::new(w, h),
            look,
            clients: HashMap::new(),
            next_client: 1,
            wins: vec![],
            focus: None,
            kb: Keyboard::default(),
            devices: vec![],
            ptr: (w as f64 / 2.0, h as f64 / 2.0),
            drawn_ptr: (w as i32 / 2, h as i32 / 2),
            drag: None,
            menu: None,
            toast: None,
            pointer_in: None,
            full: true,
            damage: Rect::default(),
            last_click: (Instant::now() - Duration::from_secs(5), 0, 0),
            children: vec![],
            runtime,
            keymap: (kfd, km.len() as u32),
            about: vec![],
            frames: 0,
            draw_ms: 0.0,
            last_draw: Instant::now() - Duration::from_secs(1),
            minute: 99,
            quit: false,
        };
        d.scan_devices();
        for p in run {
            d.launch(&p);
        }
        let started = Instant::now();
        let mut last_scan = Instant::now();
        let mut last_stats = Instant::now();
        while !d.quit {
            if seconds > 0 && started.elapsed().as_secs() >= seconds {
                break;
            }
            // what to wait on: the socket, every client, every device
            let mut fds = vec![PollFd { fd: listener.as_raw_fd(), events: 1, revents: 0 }];
            let ckeys: Vec<u64> = d.clients.keys().copied().collect();
            for k in &ckeys {
                fds.push(PollFd { fd: d.clients[k].fd(), events: 1, revents: 0 });
            }
            for dev in &d.devices {
                fds.push(PollFd { fd: dev.fd(), events: 1, revents: 0 });
            }
            let wants = d.full || !d.damage.is_empty();
            let since = d.last_draw.elapsed().as_millis() as i32;
            let timeout = if wants { (14 - since).max(0) } else { 250 };
            // SAFETY: `fds` is a live array of `fds.len()` pollfd records.
            unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, timeout) };
            if fds[0].revents != 0 {
                while let Ok((s, _)) = listener.accept() {
                    let scr = WlScreen { width: w as i32, height: h as i32, mm_width: 340, mm_height: 210, refresh_mhz: 60_000 };
                    let id = d.next_client;
                    d.next_client += 1;
                    d.clients.insert(id, Client::with(s, scr, Some(d.keymap)));
                    eprintln!("phai-display: client {id} came");
                }
            }
            for (n, k) in ckeys.iter().enumerate() {
                if fds[1 + n].revents == 0 {
                    continue;
                }
                let alive = d.clients.get_mut(k).map(|c| c.read()).unwrap_or(Ok(false));
                if !matches!(alive, Ok(true)) {
                    let err = d.clients.get(k).and_then(|c| c.error.clone());
                    eprintln!("phai-display: client {k} left{}", err.map(|e| format!(" ({e})")).unwrap_or_default());
                    d.clients.remove(k);
                    d.client_gone(*k);
                }
            }
            let base = 1 + ckeys.len();
            let mut gone = vec![];
            for n in 0..d.devices.len() {
                if fds.get(base + n).is_some_and(|f| f.revents != 0) {
                    match d.devices[n].events() {
                        Ok(evs) => {
                            let kind = d.devices[n].kind;
                            for e in evs {
                                d.input(kind, e);
                            }
                        }
                        Err(_) => gone.push(n),
                    }
                }
            }
            for n in gone.into_iter().rev() {
                eprintln!("phai-display: {} gone", d.devices[n].name);
                d.devices.remove(n);
            }
            d.sync_windows();
            d.tick();
            if (d.full || !d.damage.is_empty()) && d.last_draw.elapsed().as_millis() >= 14 {
                d.render();
            }
            if last_scan.elapsed().as_secs() >= 2 {
                d.scan_devices();
                d.children.retain_mut(|c| !matches!(c.try_wait(), Ok(Some(_))));
                last_scan = Instant::now();
            }
            if last_stats.elapsed().as_secs() >= 10 && d.frames > 0 {
                eprintln!("phai-display: {} frames, {:.1} ms each to draw, {} clients, {} windows", d.frames, d.draw_ms / d.frames as f64, d.clients.len(), d.wins.len());
                last_stats = Instant::now();
            }
        }
        let _ = std::fs::remove_file(&sock);
        for c in d.children.iter_mut() {
            let _ = c.kill();
        }
        eprintln!("phai-display: done after {} frames", d.frames);
    }

    impl Desk {
        fn w(&self) -> i32 {
            self.canvas.w as i32
        }
        fn h(&self) -> i32 {
            self.canvas.h as i32
        }

        fn scan_devices(&mut self) {
            for p in evdev::list() {
                if self.devices.iter().any(|d| d.path == p) {
                    continue;
                }
                if let Ok(dev) = Device::open(&p) {
                    if dev.kind != Kind::Other {
                        eprintln!("phai-display: {} ({:?}) at {p}", dev.name, dev.kind);
                        self.devices.push(dev);
                    }
                }
            }
        }

        fn launch(&mut self, cmd: &str) {
            if cmd == "about" {
                self.open_about();
                return;
            }
            let mut parts = cmd.split_whitespace();
            let Some(prog) = parts.next() else { return };
            match std::process::Command::new(prog).args(parts).env("WAYLAND_DISPLAY", "wayland-0").env("XDG_RUNTIME_DIR", &self.runtime).env_remove("DISPLAY").spawn() {
                Ok(c) => {
                    eprintln!("phai-display: started {cmd} ({})", c.id());
                    self.children.push(c);
                }
                Err(e) => {
                    eprintln!("phai-display: {cmd}: {e}");
                    self.toast(format!("เปิด {prog} ไม่ได้"));
                }
            }
        }

        fn open_about(&mut self) {
            let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
            let mem = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
            let field = |n: &str| mem.lines().find(|l| l.starts_with(n)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            let used = field("MemTotal:").saturating_sub(field("MemAvailable:")) / 1024;
            let ms = if self.frames > 0 { self.draw_ms / self.frames as f64 } else { 0.0 };
            self.about = vec![
                "เกี่ยวกับไผ่".into(),
                format!("Phai Desktop {} · ไผ่ วิทยาทาน", env!("CARGO_PKG_VERSION")),
                format!("Linux {} · จอ {}x{} · ใช้หน่วยความจำ {used} MiB", kernel.trim(), self.w(), self.h()),
                format!("วาดด้วย CPU ผ่าน DRM/KMS ไม่ใช้การ์ดจอ · เฉลี่ย {ms:.1} ms ต่อภาพ"),
                "ฟอนต์ Noto Sans Thai และ IBM Plex Sans Thai (OFL)".into(),
                "ภาษาไทย: น้ำ ที่ ปิ่น ญุ่ง ฤๅษี วางสระวรรณยุกต์ถูกที่".into(),
            ];
            if !self.wins.iter().any(|w| w.client == ABOUT) {
                let (x, y) = ((self.w() - 460) / 2, (self.h() - 196) / 2);
                self.wins.push(Win { client: ABOUT, toplevel: 1, surface: 0, x, y, minimized: false, saved: None, placed: true, last: Rect::default() });
            }
            self.set_focus(Some((ABOUT, 1)));
            self.full = true;
        }

        fn toast(&mut self, t: String) {
            self.toast = Some((t, Instant::now()));
            self.full = true;
        }

        /// The window's content on the screen and its picture's part, if it has a picture.
        fn content(&self, w: &Win) -> Option<(Rect, Rect)> {
            if w.client == ABOUT {
                return Some((Rect::new(w.x, w.y, 460, 196), Rect::default()));
            }
            let c = self.clients.get(&w.client)?;
            let pic = c.pictures.get(&w.surface)?;
            let geo = c.windows.iter().find(|x| x.toplevel == w.toplevel).and_then(|x| x.geometry);
            let src = match geo {
                Some((gx, gy, gw, gh)) if gw > 0 && gh > 0 => Rect::new(gx, gy, gw, gh).intersect(&Rect::new(0, 0, pic.w as i32, pic.h as i32)),
                _ => Rect::new(0, 0, pic.w as i32, pic.h as i32),
            };
            if src.is_empty() {
                return None;
            }
            Some((Rect::new(w.x, w.y, src.w, src.h), src))
        }

        fn index(&self, key: Key) -> Option<usize> {
            self.wins.iter().position(|w| (w.client, w.toplevel) == key)
        }

        fn sync_windows(&mut self) {
            let mut changed = false;
            let keys: Vec<u64> = self.clients.keys().copied().collect();
            for k in keys {
                let tops: Vec<(u32, u32)> = self.clients[&k].windows.iter().map(|w| (w.toplevel, w.surface)).collect();
                for (t, s) in &tops {
                    if self.index((k, *t)).is_none() {
                        self.wins.push(Win { client: k, toplevel: *t, surface: *s, x: 0, y: 0, minimized: false, saved: None, placed: false, last: Rect::default() });
                    }
                }
                let before = self.wins.len();
                self.wins.retain(|w| w.client != k || tops.iter().any(|(t, _)| *t == w.toplevel));
                changed |= before != self.wins.len();
                // place a window when its first picture comes
                for i in 0..self.wins.len() {
                    if self.wins[i].client == k && !self.wins[i].placed {
                        if let Some((r, _)) = self.content(&self.wins[i]) {
                            let n = self.wins.iter().filter(|w| w.placed).count() as i32 % 6;
                            let top = MENUBAR_H + TITLE_H + 8;
                            let x = ((self.w() - r.w) / 2 + (n - 2) * 28).clamp(8, (self.w() - r.w - 8).max(8));
                            let y = ((self.h() - BOTTOM - r.h + MENUBAR_H) / 2 + (n - 2) * 24).clamp(top, (self.h() - BOTTOM - r.h - 8).max(top));
                            let key = (k, self.wins[i].toplevel);
                            self.wins[i].x = x;
                            self.wins[i].y = y;
                            self.wins[i].placed = true;
                            self.set_focus(Some(key));
                            changed = true;
                        }
                    }
                }
                let asks: Vec<(u32, Ask)> = self.clients.get_mut(&k).map(|c| std::mem::take(&mut c.asks)).unwrap_or_default();
                for (t, a) in asks {
                    self.ask((k, t), a);
                }
                let fresh: Vec<u32> = self.clients.get_mut(&k).map(|c| std::mem::take(&mut c.committed)).unwrap_or_default();
                for s in fresh {
                    if let Some(i) = self.wins.iter().position(|w| w.client == k && w.surface == s && w.placed && !w.minimized) {
                        if let Some((r, _)) = self.content(&self.wins[i]) {
                            self.damage = self.damage.union(&shell::frame(r).grow(32)).union(&self.wins[i].last);
                        }
                    }
                }
                if let Some(c) = self.clients.get_mut(&k) {
                    if c.changed {
                        c.changed = false;
                        changed = true;
                    }
                }
            }
            if self.focus.is_some_and(|f| self.index(f).is_none()) {
                let top = self.wins.iter().rev().find(|w| !w.minimized && w.placed).map(|w| (w.client, w.toplevel));
                self.set_focus(top);
            }
            if changed {
                self.full = true;
            }
        }

        fn client_gone(&mut self, k: u64) {
            self.wins.retain(|w| w.client != k);
            if self.pointer_in.is_some_and(|p| p.0 == k) {
                self.pointer_in = None;
            }
            if let Some(Drag::Move { key, .. } | Drag::Resize { key, .. }) = &self.drag {
                if key.0 == k {
                    self.drag = None;
                }
            }
            self.full = true;
        }

        fn ask(&mut self, key: Key, a: Ask) {
            let Some(i) = self.index(key) else { return };
            match a {
                Ask::Move => {
                    let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
                    self.drag = Some(Drag::Move { key, dx: x - self.wins[i].x, dy: y - self.wins[i].y });
                }
                Ask::Resize(_) => {
                    if let Some((r, _)) = self.content(&self.wins[i]) {
                        self.drag = Some(Drag::Resize { key, x0: self.ptr.0 as i32, y0: self.ptr.1 as i32, w0: r.w, h0: r.h, last: Instant::now() });
                    }
                }
                Ask::Maximize(on) => {
                    if on != self.wins[i].saved.is_some() {
                        self.toggle_max(i);
                    }
                }
                Ask::Minimize => self.minimize(i),
                Ask::Fullscreen(_) => {}
            }
        }

        fn set_focus(&mut self, key: Option<Key>) {
            if self.focus == key {
                if let Some(k) = key {
                    self.raise(k);
                }
                return;
            }
            if let Some(old) = self.focus {
                if let (Some(i), Some(c)) = (self.index(old), self.clients.get_mut(&old.0)) {
                    let s = self.wins[i].surface;
                    let _ = c.keyboard_leave(s);
                    let _ = c.configure(old.1, 0, 0, &[]);
                }
            }
            self.focus = key;
            if let Some(k) = key {
                self.raise(k);
                if let Some(i) = self.index(k) {
                    let (s, max) = (self.wins[i].surface, self.wins[i].saved.is_some());
                    let (dep, locked) = self.kb.masks();
                    let group = self.kb.group;
                    let size = self.content(&self.wins[i]).map(|(r, _)| (r.w, r.h));
                    if let Some(c) = self.clients.get_mut(&k.0) {
                        let _ = c.keyboard_enter(s);
                        let _ = c.modifiers(dep, 0, locked, group);
                        let states: Vec<u32> = if max { vec![1, 4] } else { vec![4] };
                        let (cw, ch) = if max { size.unwrap_or((0, 0)) } else { (0, 0) };
                        let _ = c.configure(k.1, cw, ch, &states);
                    }
                }
            }
            self.full = true;
        }

        fn raise(&mut self, key: Key) {
            if let Some(i) = self.index(key) {
                let w = self.wins.remove(i);
                self.wins.push(w);
                self.full = true;
            }
        }

        fn minimize(&mut self, i: usize) {
            self.wins[i].minimized = true;
            let top = self.wins.iter().rev().find(|w| !w.minimized && w.placed).map(|w| (w.client, w.toplevel));
            self.set_focus(top);
            self.full = true;
        }

        fn toggle_max(&mut self, i: usize) {
            let key = (self.wins[i].client, self.wins[i].toplevel);
            let Some((r, _)) = self.content(&self.wins[i]) else { return };
            let (cw, ch, states) = match self.wins[i].saved.take() {
                Some(s) => {
                    self.wins[i].x = s.x;
                    self.wins[i].y = s.y;
                    (s.w, s.h, vec![4u32])
                }
                None => {
                    self.wins[i].saved = Some(r);
                    self.wins[i].x = 6;
                    self.wins[i].y = MENUBAR_H + TITLE_H + 6;
                    (self.w() - 12, self.h() - MENUBAR_H - TITLE_H - BOTTOM - 10, vec![1u32, 4])
                }
            };
            if let Some(c) = self.clients.get_mut(&key.0) {
                let _ = c.configure(key.1, cw, ch, &states);
            }
            self.full = true;
        }

        fn close(&mut self, i: usize) {
            let w = &self.wins[i];
            if w.client == ABOUT {
                self.wins.remove(i);
                let top = self.wins.iter().rev().find(|w| !w.minimized && w.placed).map(|w| (w.client, w.toplevel));
                self.focus = None;
                self.set_focus(top);
            } else if let Some(c) = self.clients.get_mut(&w.client) {
                let _ = c.close(w.toplevel);
            }
            self.full = true;
        }

        /// The windows drawn, bottom to top, as indexes into `wins`.
        fn shown(&self) -> Vec<usize> {
            (0..self.wins.len()).filter(|&i| !self.wins[i].minimized && self.wins[i].placed && self.content(&self.wins[i]).is_some()).collect()
        }

        /// The windows the taskbar lists, as indexes into `wins`.
        fn listed(&self) -> Vec<usize> {
            (0..self.wins.len()).filter(|&i| self.wins[i].placed).collect()
        }

        fn hit(&self, x: i32, y: i32) -> Hit {
            if let Some((q, _)) = &self.menu {
                let found = shell::find(q);
                let m = shell::menu(found.len());
                if m.panel.contains(x, y) {
                    if m.power.contains(x, y) {
                        return Hit::MenuPower;
                    }
                    for (k, r) in m.rows.iter().enumerate() {
                        if r.contains(x, y) {
                            return Hit::MenuRow(found[k]);
                        }
                    }
                    return Hit::MenuPanel;
                }
            }
            let mb = shell::menubar(self.w());
            if mb.bar.contains(x, y) {
                if mb.start.contains(x, y) {
                    return Hit::Start;
                }
                if mb.lang.contains(x, y) {
                    return Hit::Lang;
                }
                return Hit::Bar;
            }
            let d = shell::dock(self.w(), self.h(), APPS.len(), self.listed().len());
            if d.dock.contains(x, y) {
                for (k, r) in d.apps.iter().enumerate() {
                    if r.contains(x, y) {
                        return Hit::DockApp(k);
                    }
                }
                for (k, r) in d.wins.iter().enumerate() {
                    if r.contains(x, y) {
                        return Hit::DockWin(k);
                    }
                }
                return Hit::Dock;
            }
            for &i in self.shown().iter().rev() {
                if let Some((r, _)) = self.content(&self.wins[i]) {
                    if let Some(p) = shell::part(r, x, y) {
                        return Hit::Win(i, p);
                    }
                }
            }
            Hit::Desktop
        }

        fn input(&mut self, kind: Kind, e: evdev::Event) {
            let (w, h) = (self.w() as f64, self.h() as f64);
            match (e.kind, kind) {
                (EV_REL, _) => match e.code {
                    REL_X => self.ptr.0 = (self.ptr.0 + e.value as f64).clamp(0.0, w - 1.0),
                    REL_Y => self.ptr.1 = (self.ptr.1 + e.value as f64).clamp(0.0, h - 1.0),
                    REL_WHEEL => self.wheel(-(e.value as f64) * 15.0),
                    _ => {}
                },
                (EV_ABS, Kind::Absolute { x, y }) => {
                    let scale = |v: i32, r: (i32, i32), n: f64| ((v - r.0) as f64 / (r.1 - r.0).max(1) as f64 * (n - 1.0)).clamp(0.0, n - 1.0);
                    match e.code {
                        ABS_X => self.ptr.0 = scale(e.value, x, w),
                        ABS_Y => self.ptr.1 = scale(e.value, y, h),
                        _ => {}
                    }
                }
                (EV_SYN, Kind::Mouse | Kind::Absolute { .. }) => self.moved(),
                (EV_KEY, _) if e.code >= 0x110 && e.code < 0x118 => {
                    if e.value != 2 {
                        self.button(e.code, e.value == 1);
                    }
                }
                (EV_KEY, _) => self.key(e.code, e.value),
                _ => {}
            }
        }

        fn moved(&mut self) {
            let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
            if (x, y) != self.drawn_ptr {
                self.damage = self.damage.union(&shell::pointer_rect(self.drawn_ptr.0, self.drawn_ptr.1)).union(&shell::pointer_rect(x, y));
            }
            match self.drag {
                Some(Drag::Move { key, dx, dy }) => {
                    if let Some(i) = self.index(key) {
                        self.wins[i].x = x - dx;
                        self.wins[i].y = (y - dy).max(MENUBAR_H + TITLE_H);
                        self.wins[i].saved = None;
                        self.full = true;
                    }
                    return;
                }
                Some(Drag::Resize { key, x0, y0, w0, h0, last }) => {
                    if last.elapsed().as_millis() >= 40 {
                        let (nw, nh) = ((w0 + x - x0).max(160), (h0 + y - y0).max(100));
                        if let Some(c) = self.clients.get_mut(&key.0) {
                            let _ = c.configure(key.1, nw, nh, &[3, 4]);
                        }
                        self.drag = Some(Drag::Resize { key, x0, y0, w0, h0, last: Instant::now() });
                    }
                    return;
                }
                None => {}
            }
            // the program under the pointer hears where it is
            let target = match self.hit(x, y) {
                Hit::Win(i, Part::Content) if self.wins[i].client != ABOUT => {
                    let wn = &self.wins[i];
                    self.content(wn).map(|(r, src)| (wn.client, wn.surface, (x - r.x + src.x) as f64, (y - r.y + src.y) as f64))
                }
                _ => None,
            };
            match (self.pointer_in, target) {
                (Some(p), Some((c, s, lx, ly))) if p == (c, s) => {
                    if let Some(cl) = self.clients.get_mut(&c) {
                        let _ = cl.pointer_motion(lx, ly);
                    }
                }
                (old, t) => {
                    if let Some((c, s)) = old {
                        if let Some(cl) = self.clients.get_mut(&c) {
                            let _ = cl.pointer_leave(s);
                        }
                    }
                    self.pointer_in = None;
                    if let Some((c, s, lx, ly)) = t {
                        if let Some(cl) = self.clients.get_mut(&c) {
                            let _ = cl.pointer_enter(s, lx, ly);
                            self.pointer_in = Some((c, s));
                        }
                    }
                }
            }
            // hovering over a window's buttons shows their signs
            let lively = |h: Hit| matches!(h, Hit::Win(_, Part::Close | Part::Maximize | Part::Minimize) | Hit::DockApp(_) | Hit::DockWin(_));
            if lively(self.hit(x, y)) || lively(self.hit(self.drawn_ptr.0, self.drawn_ptr.1)) {
                self.full = true;
            }
        }

        fn wheel(&mut self, v: f64) {
            if let Some((c, _)) = self.pointer_in {
                if let Some(cl) = self.clients.get_mut(&c) {
                    let _ = cl.pointer_axis(0, v);
                }
            }
        }

        fn button(&mut self, code: u16, pressed: bool) {
            let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
            if !pressed {
                if self.drag.take().is_some() {
                    self.full = true;
                    return;
                }
                if let Some((c, _)) = self.pointer_in {
                    if let Some(cl) = self.clients.get_mut(&c) {
                        let _ = cl.pointer_button(code as u32, false);
                    }
                }
                return;
            }
            let hit = self.hit(x, y);
            if self.menu.is_some() && !matches!(hit, Hit::MenuRow(_) | Hit::MenuPower | Hit::MenuPanel | Hit::Start) {
                self.menu = None;
                self.full = true;
            }
            let double = self.last_click.0.elapsed().as_millis() < 400 && (self.last_click.1 - x).abs() < 6 && (self.last_click.2 - y).abs() < 6;
            self.last_click = (Instant::now(), x, y);
            match hit {
                Hit::Start => {
                    self.menu = if self.menu.is_some() { None } else { Some((String::new(), 0)) };
                    self.full = true;
                }
                Hit::MenuRow(i) => {
                    self.menu = None;
                    self.launch(APPS[i].cmd);
                    self.full = true;
                }
                Hit::MenuPower => self.power(),
                Hit::MenuPanel | Hit::Bar | Hit::Dock | Hit::Desktop => {}
                Hit::DockApp(i) => {
                    self.launch(APPS[i].cmd);
                    self.full = true;
                }
                Hit::Lang => self.switch_language(),
                Hit::DockWin(k) => {
                    let list = self.listed();
                    if let Some(&i) = list.get(k) {
                        let key = (self.wins[i].client, self.wins[i].toplevel);
                        if self.wins[i].minimized {
                            self.wins[i].minimized = false;
                            self.set_focus(Some(key));
                        } else if self.focus == Some(key) {
                            self.minimize(i);
                        } else {
                            self.set_focus(Some(key));
                        }
                    }
                    self.full = true;
                }
                Hit::Win(i, part) => {
                    let key = (self.wins[i].client, self.wins[i].toplevel);
                    if self.focus != Some(key) {
                        self.set_focus(Some(key));
                    }
                    let Some(i) = self.index(key) else { return };
                    match part {
                        Part::Close => self.close(i),
                        Part::Maximize => self.toggle_max(i),
                        Part::Minimize => self.minimize(i),
                        Part::Title if double => self.toggle_max(i),
                        Part::Title => self.drag = Some(Drag::Move { key, dx: x - self.wins[i].x, dy: y - self.wins[i].y }),
                        Part::Grip => self.ask(key, Ask::Resize(8)),
                        Part::Content => {
                            if self.kb.alt {
                                self.drag = Some(Drag::Move { key, dx: x - self.wins[i].x, dy: y - self.wins[i].y });
                            } else {
                                if self.pointer_in.is_none() {
                                    self.moved();
                                }
                                if let Some(cl) = self.clients.get_mut(&key.0) {
                                    let _ = cl.pointer_button(code as u32, true);
                                }
                            }
                        }
                    }
                }
            }
        }

        fn switch_language(&mut self) {
            self.kb.group = 1 - self.kb.group;
            self.language_changed();
        }

        fn language_changed(&mut self) {
            let t = if self.kb.group == 1 { format!("ภาษา{}", self.kb.thai.thai_name) } else { "ภาษาอังกฤษ (English)".to_string() };
            self.toast(t);
            self.send_modifiers();
        }

        fn send_modifiers(&mut self) {
            if let Some(k) = self.focus {
                let (dep, locked) = self.kb.masks();
                let g = self.kb.group;
                if let Some(c) = self.clients.get_mut(&k.0) {
                    let _ = c.modifiers(dep, 0, locked, g);
                }
            }
        }

        fn power(&mut self) {
            if std::env::var("PHAI_DESKTOP_SESSION").is_ok_and(|v| v == "1") {
                let _ = std::process::Command::new("poweroff").spawn();
            }
            self.quit = true;
        }

        fn key(&mut self, code: u16, value: i32) {
            let pressed = value != 0;
            // the way out: Ctrl+Alt+Backspace
            if pressed && code == phai_input::KEY_BACKSPACE && self.kb.ctrl && self.kb.alt {
                self.quit = true;
                return;
            }
            if value == 1 && code == phai_input::KEY_LEFTMETA {
                self.menu = if self.menu.is_some() { None } else { Some((String::new(), 0)) };
                self.full = true;
            }
            let press = if value == 2 { self.kb.key(code, true) } else { self.kb.key(code, pressed) };
            if let Some(Press::Switch(_)) = press {
                self.language_changed();
                return;
            }
            if code == phai_input::KEY_GRAVE {
                return;
            }
            if let Some((q, sel)) = self.menu.as_mut() {
                if pressed {
                    match press {
                        Some(Press::Char(c)) => {
                            q.push(c);
                            *sel = 0;
                        }
                        Some(Press::Key(phai_input::KEY_BACKSPACE)) => {
                            let stops = phai_font::shape::caret_stops(q);
                            let cut = stops.iter().rev().nth(1).copied().unwrap_or(0);
                            q.truncate(cut);
                            *sel = 0;
                        }
                        Some(Press::Key(phai_input::KEY_DOWN)) => *sel += 1,
                        Some(Press::Key(phai_input::KEY_UP)) => *sel = sel.saturating_sub(1),
                        Some(Press::Key(phai_input::KEY_ESC)) => {
                            self.menu = None;
                            self.full = true;
                            return;
                        }
                        Some(Press::Key(phai_input::KEY_ENTER)) => {
                            let found = shell::find(q);
                            let pick = found.get((*sel).min(found.len().saturating_sub(1))).copied();
                            self.menu = None;
                            if let Some(i) = pick {
                                self.launch(APPS[i].cmd);
                            }
                            self.full = true;
                            return;
                        }
                        _ => {}
                    }
                    let n = shell::find(q).len();
                    *sel = (*sel).min(n.saturating_sub(1));
                    self.full = true;
                }
                return;
            }
            if value == 2 {
                return;
            }
            if let Some(k) = self.focus {
                if let Some(c) = self.clients.get_mut(&k.0) {
                    let _ = c.key(code as u32, pressed);
                }
                if matches!(code, phai_input::KEY_LEFTSHIFT | phai_input::KEY_RIGHTSHIFT | phai_input::KEY_LEFTCTRL | phai_input::KEY_RIGHTCTRL | phai_input::KEY_LEFTALT | phai_input::KEY_RIGHTALT | phai_input::KEY_CAPSLOCK | phai_input::KEY_LEFTMETA) {
                    self.send_modifiers();
                }
            }
        }

        fn tick(&mut self) {
            let when = When::from_unix(now_unix());
            if when.minute != self.minute {
                self.minute = when.minute;
                self.full = true;
            }
            if self.toast.as_ref().is_some_and(|t| t.1.elapsed().as_millis() > 1600) {
                self.toast = None;
                self.full = true;
            }
        }

        fn render(&mut self) {
            let t = Instant::now();
            let clip = if self.full { self.canvas.full() } else { self.damage.intersect(&self.canvas.full()) };
            self.full = false;
            self.damage = Rect::default();
            if clip.is_empty() {
                return;
            }
            let (px, py) = (self.ptr.0 as i32, self.ptr.1 as i32);
            let shown = self.shown();
            let listed = self.listed();
            let hover = match self.hit(px, py) {
                Hit::Win(i, p @ (Part::Close | Part::Maximize | Part::Minimize)) => shown.iter().position(|&s| s == i).map(|k| (k, p)),
                _ => None,
            };
            let titles: Vec<String> = self
                .wins
                .iter()
                .map(|w| {
                    if w.client == ABOUT {
                        return "เกี่ยวกับไผ่".to_string();
                    }
                    let win = self.clients.get(&w.client).and_then(|c| c.windows.iter().find(|x| x.toplevel == w.toplevel));
                    match win {
                        Some(x) if !x.title.is_empty() => x.title.clone(),
                        Some(x) if !x.app_id.is_empty() => x.app_id.clone(),
                        _ => "โปรแกรม".into(),
                    }
                })
                .collect();
            let geos: Vec<Option<(Rect, Rect)>> = self.wins.iter().map(|w| self.content(w)).collect();
            let Desk { canvas, look, clients, wins, focus, menu, toast, kb, about, .. } = self;
            let mut views = Vec::new();
            for &i in &shown {
                let w = &wins[i];
                let Some((rect, src)) = geos[i] else { continue };
                let pic = if w.client == ABOUT { None } else { clients.get(&w.client).and_then(|c| c.pictures.get(&w.surface)).map(|p| (&p.px[..], p.w, src)) };
                views.push(WinView { title: &titles[i], rect, pic, active: *focus == Some((w.client, w.toplevel)), lines: if w.client == ABOUT { &about[..] } else { &[] } });
            }
            let tasks: Vec<(&str, bool)> = listed.iter().map(|&i| (titles[i].as_str(), *focus == Some((wins[i].client, wins[i].toplevel)))).collect();
            let app = focus.and_then(|f| wins.iter().position(|w| (w.client, w.toplevel) == f)).map(|i| titles[i].as_str()).unwrap_or("");
            let scene = Scene {
                windows: views,
                tasks,
                app,
                menu: menu.as_ref().map(|(q, s)| (q.as_str(), *s)),
                thai: kb.group == 1,
                when: When::from_unix(now_unix()),
                pointer: (px, py),
                hover,
                toast: toast.as_ref().map(|t| t.0.as_str()),
            };
            canvas.clip = clip;
            shell::draw(canvas, look, &scene);
            // to the screen: the rows of the clip
            let (cw, pitch) = (canvas.w, self.screen.pitch);
            let fb = self.screen.pixels_mut();
            for y in clip.y..clip.bottom() {
                let src = &canvas.px[y as usize * cw + clip.x as usize..y as usize * cw + clip.right() as usize];
                let at = y as usize * pitch + clip.x as usize * 4;
                for (d, s) in fb[at..at + src.len() * 4].chunks_exact_mut(4).zip(src) {
                    d.copy_from_slice(&s.to_le_bytes());
                }
            }
            let _ = self.screen.flush_rect(clip.x as u16, clip.y as u16, clip.w as u16, clip.h as u16);
            self.drawn_ptr = (px, py);
            for i in 0..self.wins.len() {
                let r = self.content(&self.wins[i]).map(|(r, _)| shell::frame(r).grow(32)).unwrap_or_default();
                self.wins[i].last = r;
            }
            for c in self.clients.values_mut() {
                let _ = c.frame_done();
            }
            self.frames += 1;
            self.draw_ms += t.elapsed().as_secs_f64() * 1000.0;
            self.last_draw = Instant::now();
        }
    }
}
