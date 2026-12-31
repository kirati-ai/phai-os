//! The desktop's side: a Wayland client that shows each top window as a surface of its own (with no
//! role: the window manager is told which is which, WL_SURFACE_ID) and brings the pointer, the
//! wheel, the keyboard and its map, and the screen's size.
//!
//! One buffer a window: written only while the desktop does not hold it, sent at most once a frame.

use crate::sys;
use phai_wayland::protocol::{interface, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface, wp_cursor_shape_device_v1 as shape_device, wp_cursor_shape_manager_v1 as shape_manager, Interface};
use phai_wayland::{decode, encode, header, socket, Arg, ArgType, Message};
use phai_xserver::cursor::{Cursor, Look};
use phai_xserver::input::Said;
use phai_xserver::region::{Rect, Region};
use phai_xserver::server::Server;
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// Bytes a desktop that has stopped reading is kept before it is given up.
const OUT_MOST: usize = 16 << 20;
/// Pixels turned into bytes at a time.
const STEP: usize = 64 << 10;

/// What an object of ours is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Obj {
    Registry,
    Sync,
    /// Tells that a window's surface was drawn.
    Frame(u32),
    /// A window's buffer.
    Buffer(u32),
    Surface,
    Seat,
    Output,
    Pointer,
    Keyboard,
    /// Nothing it says matters (a global that says nothing, a cursor's things).
    Quiet(&'static str),
    /// Let go; its last words may still come.
    Dead(&'static str),
}

impl Obj {
    fn interface(&self) -> &'static str {
        match self {
            Obj::Registry => "wl_registry",
            Obj::Sync | Obj::Frame(_) => "wl_callback",
            Obj::Buffer(_) => "wl_buffer",
            Obj::Surface => "wl_surface",
            Obj::Seat => "wl_seat",
            Obj::Output => "wl_output",
            Obj::Pointer => "wl_pointer",
            Obj::Keyboard => "wl_keyboard",
            Obj::Quiet(n) | Obj::Dead(n) => n,
        }
    }
}

/// How a top window is shown.
#[derive(Default)]
struct View {
    surface: u32,
    memory: Option<File>,
    room: u64,
    pool: u32,
    buffer: u32,
    /// Width, height, and whether what is behind shows through.
    size: (i32, i32, bool),
    /// The desktop holds the buffer.
    busy: bool,
    /// The callback waited for, before the next picture.
    frame: u32,
    mapped: bool,
    regions: bool,
}

/// The wheel's turn within one frame of events: in 1/120 of a notch, else in steps, else a way.
#[derive(Default, Clone, Copy)]
struct Turn {
    v120: Option<i32>,
    steps: Option<i32>,
    way: f64,
}

pub struct Desk {
    sock: UnixStream,
    inbuf: Vec<u8>,
    in_fds: VecDeque<File>,
    out: Vec<u8>,
    out_fds: VecDeque<(usize, File)>,
    objs: HashMap<u32, Obj>,
    free: Vec<u32>,
    next: u32,
    /// Globals bound, by their interface, and with what version.
    globals: HashMap<&'static str, (u32, u32)>,
    synced: bool,
    pointer: u32,
    keyboard: u32,
    shape: u32,
    views: HashMap<u32, View>,
    /// Surface to window.
    by_surface: HashMap<u32, u32>,
    over: Option<u32>,
    pointer_serial: u32,
    place: (i32, i32),
    turns: [Turn; 2],
    /// What is left of a notch, in 1/120.
    rest: [i32; 2],
    screen: (i32, i32, i32),
    mm: (i32, i32),
    cursor_surface: u32,
    cursor_buffer: u32,
    /// The pointer's picture as last told: its serial with how often one was coloured again, and
    /// which frame of it.
    pointed: Option<((u32, u32), usize)>,
    turn_at: Option<Instant>,
    frame_no: usize,
}

fn obj(a: &Arg) -> u32 {
    match a {
        Arg::Object(v) | Arg::NewId(v) | Arg::Uint(v) => *v,
        Arg::Int(v) => *v as u32,
        _ => 0,
    }
}
fn int(a: &Arg) -> i32 {
    obj(a) as i32
}
fn fixed(a: &Arg) -> f64 {
    match a {
        Arg::Fixed(f) => f.to_f64(),
        _ => 0.0,
    }
}

/// The pixels of rows `y0..y1` as a buffer holds them.
fn rows(pic: &phai_xserver::draw::Buf, y0: i32, y1: i32, shape: Option<&Region>, out: &mut Vec<u8>) {
    out.clear();
    for y in y0..y1 {
        let row = pic.row(y, 0, pic.w);
        match shape {
            None => out.extend(row.iter().flat_map(|p| p.to_ne_bytes())),
            Some(r) => {
                // nothing outside the shape; a window without see-through colours is solid inside
                let solid = if pic.depth == 32 { 0 } else { 0xff00_0000 };
                let at = out.len();
                out.resize(at + row.len() * 4, 0);
                for q in r.near(y, y + 1).iter().filter(|q| q.y0 <= y && y < q.y1) {
                    let (a, b) = (q.x0.clamp(0, pic.w) as usize, q.x1.clamp(0, pic.w) as usize);
                    for x in a..b {
                        out[at + x * 4..at + x * 4 + 4].copy_from_slice(&(row[x] | solid).to_ne_bytes());
                    }
                }
            }
        }
    }
}

/// The rows `changed` touches, as few pieces as may be.
fn spans(changed: &[Rect], h: i32) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = changed.iter().map(|r| (r.y0.clamp(0, h), r.y1.clamp(0, h))).filter(|s| s.0 < s.1).collect();
    v.sort_unstable();
    let mut out: Vec<(i32, i32)> = vec![];
    for s in v {
        match out.last_mut() {
            Some(l) if s.0 <= l.1 + 4 => l.1 = l.1.max(s.1),
            _ => out.push(s),
        }
    }
    out
}

impl Desk {
    /// Connects over `sock` and takes what the desktop offers; `s` learns the screen and the keyboard.
    pub fn start(sock: UnixStream, s: &mut Server) -> io::Result<Desk> {
        sock.set_nonblocking(true)?;
        let mut d = Desk {
            sock,
            inbuf: vec![],
            in_fds: VecDeque::new(),
            out: vec![],
            out_fds: VecDeque::new(),
            objs: HashMap::new(),
            free: vec![],
            next: 2,
            globals: HashMap::new(),
            synced: false,
            pointer: 0,
            keyboard: 0,
            shape: 0,
            views: HashMap::new(),
            by_surface: HashMap::new(),
            over: None,
            pointer_serial: 0,
            place: (0, 0),
            turns: Default::default(),
            rest: [0; 2],
            screen: (1024, 768, 60_000),
            mm: (0, 0),
            cursor_surface: 0,
            cursor_buffer: 0,
            pointed: None,
            turn_at: None,
            frame_no: 0,
        };
        let r = d.object(Obj::Registry);
        d.ask(1, "wl_display", 1, vec![Arg::NewId(r)], None);
        // the globals, then what they say of themselves (the seat's devices, the screen, the keyboard's map)
        for _ in 0..3 {
            d.sync(s)?;
        }
        for need in ["wl_compositor", "wl_shm"] {
            if !d.globals.contains_key(need) {
                return Err(io::Error::other(format!("the desktop has no {need}")));
            }
        }
        d.cursor_surface = d.object(Obj::Surface);
        let id = d.cursor_surface;
        d.ask(d.globals["wl_compositor"].0, "wl_compositor", wl_compositor::CREATE_SURFACE, vec![Arg::NewId(id)], None);
        Ok(d)
    }

    pub fn sock(&self) -> &UnixStream {
        &self.sock
    }
    /// Something still waits to be written.
    pub fn waits(&self) -> bool {
        !self.out.is_empty()
    }

    fn sync(&mut self, s: &mut Server) -> io::Result<()> {
        let id = self.object(Obj::Sync);
        self.synced = false;
        self.ask(1, "wl_display", 0, vec![Arg::NewId(id)], None);
        let end = Instant::now() + Duration::from_secs(10);
        while !self.synced {
            self.flush()?;
            let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
            if left == 0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the desktop does not answer"));
            }
            sys::wait(&mut [sys::pollfd(&self.sock, sys::IN | if self.waits() { sys::OUT } else { 0 })], left)?;
            self.read(s)?;
        }
        Ok(())
    }

    fn object(&mut self, o: Obj) -> u32 {
        let id = self.free.pop().unwrap_or_else(|| {
            self.next += 1;
            self.next - 1
        });
        self.objs.insert(id, o);
        id
    }

    fn let_go(&mut self, id: u32) {
        if let Some(o) = self.objs.get_mut(&id) {
            *o = Obj::Dead(o.interface());
        }
    }

    fn ask(&mut self, id: u32, name: &str, op: u16, args: Vec<Arg>, fd: Option<File>) {
        let Some(m) = interface(name).and_then(|i: &Interface| i.requests.get(op as usize)) else { return };
        let at = self.out.len();
        match encode(&Message { object: id, opcode: op, args }, &m.signature(), &mut self.out) {
            Ok(()) => {
                if let Some(f) = fd {
                    self.out_fds.push_back((at, f));
                }
            }
            Err(e) => {
                self.out.truncate(at);
                eprintln!("phai-xserver: {name}.{}: {e}", m.name);
            }
        }
    }

    pub fn flush(&mut self) -> io::Result<()> {
        while !self.out.is_empty() {
            // the descriptors go with bytes at or before their own message
            let n = self.out_fds.len().min(socket::MAX_FDS);
            let end = self.out_fds.get(n).map_or(self.out.len(), |f| f.0);
            let fds: Vec<_> = self.out_fds.iter().take(n).map(|f| f.1.as_raw_fd()).collect();
            match socket::send(&self.sock, &self.out[..end], &fds) {
                Ok(w) => {
                    self.out.drain(..w);
                    self.out_fds.drain(..n);
                    self.out_fds.iter_mut().for_each(|f| f.0 = f.0.saturating_sub(w));
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        if self.out.len() > OUT_MOST {
            return Err(io::Error::other("the desktop does not read"));
        }
        Ok(())
    }

    /// What the desktop said, done.
    pub fn read(&mut self, s: &mut Server) -> io::Result<()> {
        let mut b = vec![0; 32 << 10];
        for _ in 0..16 {
            let mut fds = vec![];
            let r = socket::recv(&self.sock, &mut b, &mut fds);
            self.in_fds.extend(fds.into_iter().map(sys::came));
            match r {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.inbuf.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let buf = std::mem::take(&mut self.inbuf);
        let mut at = 0;
        while let Ok((id, op, len)) = header(&buf[at..]) {
            if buf.len() - at < len {
                break;
            }
            let o = self.objs.get(&id).copied();
            let name = if id == 1 { "wl_display" } else { o.map_or("", |o| o.interface()) };
            if let Some(m) = interface(name).and_then(|i| i.events.get(op as usize)) {
                let sig = m.signature();
                let fd = if sig.contains(&ArgType::Fd) { self.in_fds.pop_front() } else { None };
                let (m, _) = decode(&buf[at..], &sig).map_err(|e| io::Error::other(format!("{name}.{}: {e}", m.name)))?;
                if id == 1 {
                    self.display(op, &m.args)?;
                } else if let Some(o) = o {
                    self.told(s, id, o, op, &m.args, fd);
                }
            }
            at += len;
        }
        self.inbuf = buf[at..].to_vec();
        Ok(())
    }

    fn display(&mut self, op: u16, a: &[Arg]) -> io::Result<()> {
        if op == 0 {
            let on = self.objs.get(&obj(&a[0])).map_or("?", |o| o.interface());
            return Err(io::Error::other(format!("the desktop's error {} on {on} {}: {:?}", obj(&a[1]), obj(&a[0]), a[2])));
        }
        let id = obj(&a[0]);
        if self.objs.remove(&id).is_some() && id < 0xff00_0000 {
            self.free.push(id);
        }
        Ok(())
    }

    fn told(&mut self, s: &mut Server, id: u32, o: Obj, op: u16, a: &[Arg], fd: Option<File>) {
        match o {
            Obj::Registry if op == wl_registry::event::GLOBAL => {
                let Arg::String(Some(name)) = &a[1] else { return };
                let Some((name, most, what)) = [
                    ("wl_compositor", 4, Obj::Quiet("wl_compositor")),
                    ("wl_shm", 1, Obj::Quiet("wl_shm")),
                    ("wl_seat", 8, Obj::Seat),
                    ("wl_output", 2, Obj::Output),
                    ("wp_cursor_shape_manager_v1", 1, Obj::Quiet("wp_cursor_shape_manager_v1")),
                ]
                .into_iter()
                .find(|g| g.0 == name && !self.globals.contains_key(g.0)) else { return };
                let (v, n) = (obj(&a[2]).min(most), self.object(what));
                self.globals.insert(name, (n, v));
                self.ask(id, "wl_registry", wl_registry::BIND, vec![Arg::Uint(obj(&a[0])), Arg::String(Some(name.into())), Arg::Uint(v), Arg::NewId(n)], None);
            }
            Obj::Sync => self.synced = true,
            Obj::Frame(w) => {
                if let Some(v) = self.views.get_mut(&w).filter(|v| v.frame == id) {
                    v.frame = 0;
                }
            }
            Obj::Buffer(w) => {
                if let Some(v) = self.views.get_mut(&w).filter(|v| v.buffer == id) {
                    v.busy = false;
                }
            }
            Obj::Seat if op == wl_seat::event::CAPABILITIES => {
                let has = obj(&a[0]);
                if has & 1 != 0 && self.pointer == 0 {
                    self.pointer = self.object(Obj::Pointer);
                    self.ask(id, "wl_seat", wl_seat::GET_POINTER, vec![Arg::NewId(self.pointer)], None);
                }
                if has & 2 != 0 && self.keyboard == 0 {
                    self.keyboard = self.object(Obj::Keyboard);
                    self.ask(id, "wl_seat", wl_seat::GET_KEYBOARD, vec![Arg::NewId(self.keyboard)], None);
                }
            }
            Obj::Output => {
                match op {
                    wl_output::event::GEOMETRY => self.mm = (int(&a[2]), int(&a[3])),
                    wl_output::event::MODE if obj(&a[0]) & 1 != 0 => self.screen = (int(&a[1]), int(&a[2]), int(&a[3])),
                    _ => return,
                }
                let (w, h, hz) = self.screen;
                // a screen that does not say its size: 96 dots an inch
                let mm = |mm: i32, px: i32| if mm > 0 { mm } else { px * 254 / 960 };
                s.randr.hz = (hz / 1000).clamp(1, 1000) as _;
                s.resize_screen(w, h, (mm(self.mm.0, w), mm(self.mm.1, h)));
            }
            Obj::Pointer => self.pointer_said(s, op, a),
            Obj::Keyboard => self.keyboard_said(s, op, a, fd),
            _ => {}
        }
    }

    fn pointer_said(&mut self, s: &mut Server, op: u16, a: &[Arg]) {
        use wl_pointer::event as ev;
        match op {
            ev::ENTER | ev::MOTION => {
                let at = if op == ev::ENTER { 2 } else { 1 };
                if op == ev::ENTER {
                    self.pointer_serial = obj(&a[0]);
                    self.over = self.by_surface.get(&obj(&a[1])).copied();
                    (self.pointed, self.turns, self.rest) = (None, Default::default(), [0; 2]);
                }
                self.place = (fixed(&a[at]).floor() as i32, fixed(&a[at + 1]).floor() as i32);
                if let Some(w) = self.over {
                    s.say(Said::Over(w, self.place.0, self.place.1));
                }
            }
            ev::LEAVE => {
                self.over = None;
                s.say(Said::Left);
            }
            ev::BUTTON => {
                let b = match obj(&a[2]) {
                    0x110 => 1,
                    0x111 => 3,
                    0x112 => 2,
                    b @ 0x113..=0x11f => (b - 0x113 + 8) as u8,
                    _ => return,
                };
                s.say(Said::Button(b, obj(&a[3]) == 1));
            }
            ev::AXIS => self.turns[obj(&a[1]) as usize & 1].way += fixed(&a[2]),
            ev::AXIS_DISCRETE => self.turns[obj(&a[0]) as usize & 1].steps = Some(int(&a[1])),
            ev::AXIS_VALUE120 => self.turns[obj(&a[0]) as usize & 1].v120 = Some(int(&a[1])),
            _ => {}
        }
        // before version 5 there are no frames: every event is one
        let alone = self.globals.get("wl_seat").is_some_and(|g| g.1 < 5);
        if op == ev::FRAME || alone && op == ev::AXIS {
            for (i, t) in std::mem::take(&mut self.turns).into_iter().enumerate() {
                // a finger's way: 10 to a notch, as the desktop's own wheel gives
                let v = t.v120.or(t.steps.map(|n| n.saturating_mul(120))).unwrap_or((t.way * 12.0) as i32);
                self.rest[i] = self.rest[i].saturating_add(v).clamp(-120 * 32, 120 * 32);
                while self.rest[i].abs() >= 120 {
                    let up = self.rest[i] < 0;
                    self.rest[i] += if up { 120 } else { -120 };
                    let b = [[5, 4], [7, 6]][i][up as usize];
                    s.say(Said::Button(b, true));
                    s.say(Said::Button(b, false));
                }
            }
        }
    }

    fn keyboard_said(&mut self, s: &mut Server, op: u16, a: &[Arg], fd: Option<File>) {
        use wl_keyboard::event as ev;
        match op {
            ev::KEYMAP => {
                let n = obj(&a[2]) as usize;
                let Some(f) = fd.filter(|_| obj(&a[0]) == 1 && n <= 4 << 20) else { return };
                let mut b = vec![0; n];
                if f.read_exact_at(&mut b, 0).is_ok() {
                    while b.last() == Some(&0) {
                        b.pop();
                    }
                    s.keymap(&String::from_utf8_lossy(&b));
                }
            }
            ev::LEAVE => s.keyboard_left(),
            ev::KEY => {
                if let Ok(k) = u8::try_from(obj(&a[2]).saturating_add(8)) {
                    s.say(Said::Key(k, obj(&a[3]) == 1, false));
                }
            }
            ev::MODIFIERS => s.modifiers(obj(&a[1]), obj(&a[2]), obj(&a[3]), obj(&a[4])),
            ev::REPEAT_INFO => {
                let (rate, after) = (int(&a[0]), int(&a[1]).clamp(1, 60_000) as u32);
                s.input.repeat_after = if rate > 0 { after } else { 0 };
                s.input.repeat_every = 1000 / rate.clamp(1, 1000) as u32;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ windows

    /// Every top window that changed, shown.
    pub fn show(&mut self, s: &mut Server) {
        if self.views.len() > s.tops.len() || self.views.keys().any(|w| !s.tops.contains_key(w)) {
            let gone: Vec<u32> = self.views.keys().filter(|w| !s.tops.contains_key(w)).copied().collect();
            for w in gone {
                self.remove(w);
            }
        }
        let todo: Vec<u32> = s.tops.iter().filter(|(w, t)| t.shown && (t.fresh || !t.changed.is_empty()) || self.views.get(w).is_some_and(|v| v.mapped != t.shown)).map(|(w, _)| *w).collect();
        for w in todo {
            self.show_one(s, w);
        }
    }

    fn remove(&mut self, w: u32) {
        let Some(v) = self.views.remove(&w) else { return };
        for (id, name, op) in [(v.buffer, "wl_buffer", 0), (v.pool, "wl_shm_pool", wl_shm_pool::DESTROY), (v.surface, "wl_surface", wl_surface::DESTROY)] {
            if id != 0 {
                self.ask(id, name, op, vec![], None);
                self.let_go(id);
            }
        }
        self.let_go(v.frame);
        self.by_surface.remove(&v.surface);
        if self.over == Some(w) {
            self.over = None;
        }
    }

    fn show_one(&mut self, s: &mut Server, w: u32) {
        let mut v = self.views.remove(&w).unwrap_or_default();
        self.show_view(s, w, &mut v);
        self.views.insert(w, v);
    }

    fn show_view(&mut self, s: &mut Server, w: u32, v: &mut View) {
        let Some(t) = s.tops.get_mut(&w) else { return };
        if !t.shown {
            if std::mem::take(&mut v.mapped) {
                self.ask(v.surface, "wl_surface", wl_surface::ATTACH, vec![Arg::Object(0), Arg::Int(0), Arg::Int(0)], None);
                self.ask(v.surface, "wl_surface", wl_surface::COMMIT, vec![], None);
                let f = std::mem::take(&mut v.frame);
                self.let_go(f);
            }
            t.changed.clear();
            return;
        }
        if v.surface == 0 {
            v.surface = self.object(Obj::Surface);
            self.by_surface.insert(v.surface, w);
            self.ask(self.globals["wl_compositor"].0, "wl_compositor", wl_compositor::CREATE_SURFACE, vec![Arg::NewId(v.surface)], None);
        }
        if v.busy || v.frame != 0 {
            return;
        }
        let (Some(t), Some(win)) = (s.tops.get_mut(&w), s.windows.get(&w)) else { return };
        let pic = t.pic.borrow();
        let bw = win.bw;
        let shape = win.bounding.as_ref().map(|r| r.moved(bw, bw));
        let size = (pic.w, pic.h, pic.depth == 32 || shape.is_some());
        if pic.w < 1 || pic.h < 1 {
            return;
        }
        let mut whole = t.fresh || !v.mapped;
        if v.buffer == 0 || v.size != size {
            if !self.buffer(w, v, size) {
                return;
            }
            whole = true;
        }
        let all = [pic.rect()];
        let changed: &[Rect] = if whole { &all } else { &t.changed };
        let Some(m) = &v.memory else { return };
        let mut bytes = Vec::new();
        for (y0, y1) in spans(changed, pic.h) {
            let step = (STEP / pic.w as usize).max(1) as i32;
            let mut y = y0;
            while y < y1 {
                let e = (y + step).min(y1);
                rows(&pic, y, e, shape.as_ref(), &mut bytes);
                if let Err(e) = m.write_all_at(&bytes, y as u64 * pic.w as u64 * 4) {
                    eprintln!("phai-xserver: a window's picture: {e}");
                    return;
                }
                y = e;
            }
        }
        // where it takes the pointer, when not everywhere
        let input = match (&win.input, &win.bounding) {
            (Some(a), Some(b)) => Some(a.and(b).moved(bw, bw)),
            (a, b) => a.as_ref().or(b.as_ref()).map(|r| r.moved(bw, bw)),
        };
        let damage: Vec<Vec<Arg>> = changed.iter().map(|r| r.and(&all[0])).filter(|r| !r.empty()).map(|r| vec![Arg::Int(r.x0), Arg::Int(r.y0), Arg::Int(r.w()), Arg::Int(r.h())]).collect();
        drop(pic);
        if t.fresh && (input.is_some() || v.regions) {
            v.regions = input.is_some();
            let mut region = 0;
            if let Some(r) = input {
                region = self.object(Obj::Quiet("wl_region"));
                self.ask(self.globals["wl_compositor"].0, "wl_compositor", wl_compositor::CREATE_REGION, vec![Arg::NewId(region)], None);
                for q in r.rects().iter().take(4096) {
                    self.ask(region, "wl_region", wl_region::ADD, vec![Arg::Int(q.x0), Arg::Int(q.y0), Arg::Int(q.w()), Arg::Int(q.h())], None);
                }
            }
            self.ask(v.surface, "wl_surface", wl_surface::SET_INPUT_REGION, vec![Arg::Object(region)], None);
            if region != 0 {
                self.ask(region, "wl_region", wl_region::DESTROY, vec![], None);
                self.let_go(region);
            }
        }
        self.ask(v.surface, "wl_surface", wl_surface::ATTACH, vec![Arg::Object(v.buffer), Arg::Int(0), Arg::Int(0)], None);
        // before version 4 damage is told in the surface's own measure, which here is the same
        let op = if self.globals["wl_compositor"].1 >= 4 { wl_surface::DAMAGE_BUFFER } else { wl_surface::DAMAGE };
        for d in damage {
            self.ask(v.surface, "wl_surface", op, d, None);
        }
        v.frame = self.object(Obj::Frame(w));
        self.ask(v.surface, "wl_surface", wl_surface::FRAME, vec![Arg::NewId(v.frame)], None);
        self.ask(v.surface, "wl_surface", wl_surface::COMMIT, vec![], None);
        t.changed.clear();
        t.fresh = false;
        v.busy = true;
        if !std::mem::replace(&mut v.mapped, true) {
            t.surface = v.surface;
            s.surface_told(w, v.surface);
        }
    }

    /// A buffer of this size for `v`, in the memory it has when that is of a size with it.
    fn buffer(&mut self, w: u32, v: &mut View, size: (i32, i32, bool)) -> bool {
        let need = size.0 as u64 * size.1 as u64 * 4;
        if v.buffer != 0 {
            self.ask(v.buffer, "wl_buffer", 0, vec![], None);
            self.let_go(std::mem::take(&mut v.buffer));
        }
        if v.pool == 0 || v.room < need || v.room / 4 > need {
            if v.pool != 0 {
                self.ask(v.pool, "wl_shm_pool", wl_shm_pool::DESTROY, vec![], None);
                self.let_go(std::mem::take(&mut v.pool));
            }
            // room to grow by an eighth: a window drawn larger by its edge
            let room = (need + need / 8).next_multiple_of(4096).min(i32::MAX as u64);
            let Some((f, p)) = self.pool(room) else { return false };
            (v.memory, v.pool, v.room) = (Some(f), p, room);
        }
        v.buffer = self.object(Obj::Buffer(w));
        v.size = size;
        self.ask(v.pool, "wl_shm_pool", wl_shm_pool::CREATE_BUFFER, vec![Arg::NewId(v.buffer), Arg::Int(0), Arg::Int(size.0), Arg::Int(size.1), Arg::Int(size.0 * 4), Arg::Uint(!size.2 as u32)], None);
        true
    }

    fn pool(&mut self, room: u64) -> Option<(File, u32)> {
        let f = match sys::memory(room).and_then(|f| Ok((f.try_clone()?, f))) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("phai-xserver: {room} bytes of memory to share: {e}");
                return None;
            }
        };
        let p = self.object(Obj::Quiet("wl_shm_pool"));
        self.ask(self.globals["wl_shm"].0, "wl_shm", wl_shm::CREATE_POOL, vec![Arg::NewId(p), Arg::Fd, Arg::Int(room as i32)], Some(f.0));
        Some((f.1, p))
    }

    // ------------------------------------------------------------------ the pointer's picture

    /// The pointer as it should look now, told; when to look again, for one that moves.
    pub fn point(&mut self, s: &Server) -> Option<Instant> {
        if self.over.is_none() || self.pointer == 0 {
            self.turn_at = None;
            return None;
        }
        let look = s.pointer_look();
        let serial = (look.as_ref().map_or(0, |c| c.serial), s.input.recolored);
        let now = Instant::now();
        if self.pointed.map(|p| p.0) != Some(serial) {
            (self.frame_no, self.turn_at) = (0, None);
        } else if self.turn_at.is_some_and(|t| now >= t) {
            self.frame_no += 1;
        }
        if self.pointed != Some((serial, self.frame_no)) {
            self.pointed = Some((serial, self.frame_no));
            self.turn_at = None;
            match look.as_deref().map(|c| &c.look) {
                Some(Look::Moving(f)) if !f.is_empty() => {
                    let (c, ms) = &f[self.frame_no % f.len()];
                    self.picture(c);
                    self.turn_at = (f.len() > 1).then(|| now + Duration::from_millis((*ms).max(16) as u64));
                }
                None | Some(Look::Moving(_)) => self.named(1),
                Some(Look::Named(n)) => self.named(*n),
                _ => {
                    if let Some(c) = look.as_deref() {
                        self.picture(c);
                    }
                }
            }
        }
        self.turn_at
    }

    fn named(&mut self, shape: u32) {
        if self.shape == 0 {
            let Some(m) = self.globals.get("wp_cursor_shape_manager_v1").copied() else { return };
            self.shape = self.object(Obj::Quiet("wp_cursor_shape_device_v1"));
            self.ask(m.0, "wp_cursor_shape_manager_v1", shape_manager::GET_POINTER, vec![Arg::NewId(self.shape), Arg::Object(self.pointer)], None);
        }
        self.ask(self.shape, "wp_cursor_shape_device_v1", shape_device::SET_SHAPE, vec![Arg::Uint(self.pointer_serial), Arg::Uint(shape)], None);
    }

    fn picture(&mut self, c: &Cursor) {
        let (w, h, hx, hy, px) = match &c.look {
            Look::Picture { w, h, hx, hy, px, .. } => (*w, *h, *hx, *hy, px.borrow()),
            Look::Named(n) => return self.named(*n),
            Look::Moving(_) => return self.named(1),
        };
        let none = w < 1 || h < 1 || px.iter().all(|p| p >> 24 == 0);
        if !none {
            let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_ne_bytes()).collect();
            let Some((f, pool)) = self.pool(bytes.len() as u64) else { return };
            if f.write_all_at(&bytes, 0).is_err() {
                return;
            }
            let b = self.object(Obj::Quiet("wl_buffer"));
            self.ask(pool, "wl_shm_pool", wl_shm_pool::CREATE_BUFFER, vec![Arg::NewId(b), Arg::Int(0), Arg::Int(w), Arg::Int(h), Arg::Int(w * 4), Arg::Uint(0)], None);
            self.ask(pool, "wl_shm_pool", wl_shm_pool::DESTROY, vec![], None);
            self.let_go(pool);
            let c = self.cursor_surface;
            self.ask(c, "wl_surface", wl_surface::ATTACH, vec![Arg::Object(b), Arg::Int(0), Arg::Int(0)], None);
            self.ask(c, "wl_surface", wl_surface::DAMAGE, vec![Arg::Int(0), Arg::Int(0), Arg::Int(w), Arg::Int(h)], None);
            self.ask(c, "wl_surface", wl_surface::COMMIT, vec![], None);
            let was = std::mem::replace(&mut self.cursor_buffer, b);
            if was != 0 {
                self.ask(was, "wl_buffer", 0, vec![], None);
                self.let_go(was);
            }
        }
        let on = if none { 0 } else { self.cursor_surface };
        self.ask(self.pointer, "wl_pointer", wl_pointer::SET_CURSOR, vec![Arg::Uint(self.pointer_serial), Arg::Object(on), Arg::Int(hx), Arg::Int(hy)], None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_that_changed() {
        let r = |y0, y1| Rect { x0: 1, y0, x1: 5, y1 };
        assert_eq!(spans(&[r(50, 60), r(-5, 10), r(12, 20), r(90, 300), r(7, 7)], 100), [(0, 20), (50, 60), (90, 100)]);
        assert!(spans(&[], 9).is_empty());
    }

    #[test]
    fn a_shape_cut_out() {
        let mut p = phai_xserver::draw::Buf::new(4, 2, 24);
        p.put(1, 1, 0x112233);
        let s = Region::from_rects(&[Rect { x0: 1, y0: 1, x1: 3, y1: 9 }]);
        let mut b = vec![];
        rows(&p, 0, 2, Some(&s), &mut b);
        let v: Vec<u32> = b.chunks(4).map(|c| u32::from_ne_bytes(c.try_into().unwrap())).collect();
        assert_eq!(v, [0, 0, 0, 0, 0, 0xff112233, 0xff000000, 0]);
    }
}
