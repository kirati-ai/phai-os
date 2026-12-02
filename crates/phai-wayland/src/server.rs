//! The compositor's side of one client (desktop/docs/plan.md stages 1-3): its objects, the globals
//! it may bind (wl_compositor, wl_shm, xdg_wm_base, wl_seat, wl_output), shared memory pools mapped
//! from the descriptors it sends, surfaces whose committed pictures are kept for the screen,
//! xdg toplevels (title, app id, window geometry, configure, move, resize, maximize, minimize,
//! close), frame callbacks answered after each repaint, and the pointer and keyboard (wl_seat).
//! Every request is read by the tables `build.rs` makes from the protocol XML.

use crate::protocol::{interface, wl_buffer, wl_callback, wl_display, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, xdg_surface, xdg_toplevel, xdg_wm_base};
use crate::socket;
use crate::{decode, encode, header, Arg, Fixed, Message};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::unix::io::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;

extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
}

/// A shared memory pool, mapped read-only.
struct Pool {
    fd: RawFd,
    ptr: *mut u8,
    size: usize,
}

impl Pool {
    fn map(fd: RawFd, size: usize) -> io::Result<Pool> {
        // SAFETY: a shared read-only mapping of a descriptor the client sent; the kernel checks
        // fd and size; MAP_FAILED (-1) is checked.
        let p = unsafe { mmap(std::ptr::null_mut(), size.max(1), 1, 1, fd, 0) };
        if p as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Pool { fd, ptr: p, size })
    }

    fn bytes(&self, off: usize, len: usize) -> Option<&[u8]> {
        if off.checked_add(len)? > self.size {
            return None;
        }
        // SAFETY: inside the mapping; the client may change the bytes meanwhile, which is the
        // protocol's contract (it must not until the buffer is released) and harms only its picture.
        Some(unsafe { std::slice::from_raw_parts(self.ptr.add(off), len) })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: unmapping what map() mapped, once; then closing the descriptor we own.
        unsafe {
            munmap(self.ptr, self.size.max(1));
        }
        socket::close_fd(self.fd);
    }
}

enum Obj {
    Display,
    Registry,
    Callback,
    Compositor,
    Shm,
    /// Shared with the buffers made from it: wl_shm_pool.destroy leaves them their memory.
    Pool(Rc<Pool>),
    Buffer { pool: Rc<Pool>, offset: i32, width: i32, height: i32, stride: i32, format: u32 },
    Surface { pending: Option<u32>, attached: bool, frames: Vec<u32> },
    WmBase,
    XdgSurface { surface: u32, configured: bool },
    Toplevel { xdg: u32 },
    Seat,
    Pointer,
    Keyboard,
    Output,
    Other(&'static str),
}

impl Obj {
    fn interface(&self) -> &'static str {
        match self {
            Obj::Display => "wl_display",
            Obj::Registry => "wl_registry",
            Obj::Callback => "wl_callback",
            Obj::Compositor => "wl_compositor",
            Obj::Shm => "wl_shm",
            Obj::Pool(_) => "wl_shm_pool",
            Obj::Buffer { .. } => "wl_buffer",
            Obj::Surface { .. } => "wl_surface",
            Obj::WmBase => "xdg_wm_base",
            Obj::XdgSurface { .. } => "xdg_surface",
            Obj::Toplevel { .. } => "xdg_toplevel",
            Obj::Seat => "wl_seat",
            Obj::Pointer => "wl_pointer",
            Obj::Keyboard => "wl_keyboard",
            Obj::Output => "wl_output",
            Obj::Other(n) => n,
        }
    }
}

/// The globals this compositor offers: (name, interface, version).
pub const GLOBALS: [(u32, &str, u32); 7] = [(1, "wl_compositor", 4), (2, "wl_shm", 1), (3, "xdg_wm_base", 2), (4, "wl_seat", 5), (5, "wl_output", 2), (6, "wl_subcompositor", 1), (7, "wl_data_device_manager", 3)];

/// What a test reads back.
#[derive(Debug, Default, Clone)]
pub struct Seen {
    pub bound: Vec<String>,
    pub toplevels: u32,
    pub title: Option<String>,
    pub acked: u32,
    /// Commits that carried a buffer, with the buffer's size and a sum of its pixels.
    pub frames: Vec<(i32, i32, u64)>,
    pub lit: u64,
}

/// A surface's committed picture: premultiplied ARGB (0xAARRGGBB), rows top to bottom.
#[derive(Debug, Clone, Default)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

/// A toplevel window as the compositor sees it.
#[derive(Debug, Clone, Default)]
pub struct Window {
    pub toplevel: u32,
    pub surface: u32,
    pub title: String,
    pub app_id: String,
    /// The part of the picture that is the window (xdg_surface.set_window_geometry), without
    /// any shadow the client draws: x, y, w, h.
    pub geometry: Option<(i32, i32, i32, i32)>,
}

/// What a client asked the compositor to do with one of its windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Move,
    Resize(u32),
    Maximize(bool),
    Minimize,
    Fullscreen(bool),
}

/// The screen as clients learn it through wl_output.
#[derive(Debug, Clone, Copy)]
pub struct Screen {
    pub width: i32,
    pub height: i32,
    pub mm_width: i32,
    pub mm_height: i32,
    pub refresh_mhz: i32,
}

pub struct Client {
    stream: UnixStream,
    inbuf: Vec<u8>,
    fds: VecDeque<RawFd>,
    objects: HashMap<u32, Obj>,
    versions: HashMap<u32, u32>,
    serial: u32,
    start: std::time::Instant,
    waiting_frames: Vec<u32>,
    configure_sent: Vec<u32>,
    screen: Screen,
    /// The XKB keymap given to keyboards: (descriptor, size with its closing zero).
    keymap: Option<(RawFd, u32)>,
    pub pictures: HashMap<u32, Picture>,
    pub windows: Vec<Window>,
    pub asks: Vec<(u32, Ask)>,
    /// Something to draw again (a new or gone window, a title).
    pub changed: bool,
    /// Surfaces with a new picture since the compositor last looked.
    pub committed: Vec<u32>,
    pub seen: Seen,
    pub error: Option<String>,
}

impl Client {
    pub fn new(stream: UnixStream) -> Client {
        Client::with(stream, Screen { width: 1280, height: 800, mm_width: 340, mm_height: 210, refresh_mhz: 60_000 }, None)
    }

    /// A client of a screen this size, whose keyboards get `keymap` (an XKB v1 keymap in a
    /// sealed memory file: descriptor and size).
    pub fn with(stream: UnixStream, screen: Screen, keymap: Option<(RawFd, u32)>) -> Client {
        let mut objects = HashMap::new();
        objects.insert(1, Obj::Display);
        Client {
            stream,
            inbuf: Vec::new(),
            fds: VecDeque::new(),
            objects,
            versions: HashMap::new(),
            serial: 0,
            start: std::time::Instant::now(),
            waiting_frames: vec![],
            configure_sent: vec![],
            screen,
            keymap,
            pictures: HashMap::new(),
            windows: vec![],
            asks: vec![],
            changed: false,
            committed: vec![],
            seen: Seen::default(),
            error: None,
        }
    }

    pub fn fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }

    fn send_fds(&mut self, object: u32, opcode: u16, args: Vec<Arg>, fds: &[RawFd]) -> io::Result<()> {
        let iface = self.objects.get(&object).map(|o| o.interface()).unwrap_or("wl_display");
        let desc = &interface(iface).ok_or_else(|| io::Error::other("no interface"))?.events[opcode as usize];
        let mut out = Vec::new();
        encode(&Message { object, opcode, args }, &desc.signature(), &mut out).map_err(|e| io::Error::other(format!("{e:?}")))?;
        socket::send(&self.stream, &out, fds)?;
        Ok(())
    }

    fn send(&mut self, object: u32, opcode: u16, args: Vec<Arg>) -> io::Result<()> {
        self.send_fds(object, opcode, args, &[])
    }

    fn fail(&mut self, object: u32, code: u32, message: String) -> io::Result<()> {
        let _ = self.send(1, wl_display::event::ERROR, vec![Arg::Object(object), Arg::Uint(code), Arg::String(Some(message.clone()))]);
        self.error = Some(message);
        Ok(())
    }

    fn now_ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    /// Reads what has arrived and handles every whole request. `Ok(false)`: the client left.
    pub fn read(&mut self) -> io::Result<bool> {
        let mut buf = [0u8; 4096];
        let mut fds = Vec::new();
        let n = socket::recv(&self.stream, &mut buf, &mut fds)?;
        self.fds.extend(fds);
        if n == 0 {
            return Ok(false);
        }
        self.inbuf.extend_from_slice(&buf[..n]);
        loop {
            let Ok((object, opcode, size)) = header(&self.inbuf) else { break };
            if self.inbuf.len() < size {
                break;
            }
            let Some(obj) = self.objects.get(&object) else {
                // a request to an object already gone (a race the protocol allows): skip it
                self.inbuf.drain(..size.max(8));
                continue;
            };
            let iface = obj.interface();
            let Some(desc) = interface(iface).and_then(|i| i.requests.get(opcode as usize)) else {
                self.fail(object, wl_display::error::INVALID_METHOD, format!("{iface} has no request {opcode}"))?;
                return Ok(false);
            };
            let (msg, used) = decode(&self.inbuf, &desc.signature()).map_err(|e| io::Error::other(format!("{e:?}")))?;
            self.inbuf.drain(..used);
            let mut fds = Vec::new();
            for a in &msg.args {
                if *a == Arg::Fd {
                    fds.push(self.fds.pop_front().ok_or_else(|| io::Error::other("a request wants a descriptor that did not come"))?);
                }
            }
            // a new object of an interface this compositor only records
            for (k, d) in desc.args.iter().enumerate() {
                if let (Some(Arg::NewId(id)), Some(i)) = (msg.args.get(k), d.interface) {
                    self.objects.entry(*id).or_insert(Obj::Other(i));
                }
            }
            self.handle(iface, desc.name, desc.destructor, msg, fds)?;
            if self.error.is_some() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn handle(&mut self, iface: &str, name: &str, destructor: bool, m: Message, fds: Vec<RawFd>) -> io::Result<()> {
        let a = &m.args;
        let u = |i: usize| match a.get(i) {
            Some(Arg::Uint(v)) | Some(Arg::NewId(v)) | Some(Arg::Object(v)) => *v,
            Some(Arg::Int(v)) => *v as u32,
            _ => 0,
        };
        let int = |i: usize| match a.get(i) {
            Some(Arg::Int(v)) => *v,
            Some(Arg::Uint(v)) => *v as i32,
            _ => 0,
        };
        let text = |i: usize| match a.get(i) {
            Some(Arg::String(Some(s))) => s.clone(),
            _ => String::new(),
        };
        match (iface, name) {
            ("wl_display", "sync") => {
                let cb = u(0);
                self.objects.insert(cb, Obj::Callback);
                let t = self.serial;
                self.send(cb, wl_callback::event::DONE, vec![Arg::Uint(t)])?;
                self.objects.remove(&cb);
                self.send(1, wl_display::event::DELETE_ID, vec![Arg::Uint(cb)])?;
            }
            ("wl_display", "get_registry") => {
                let r = u(0);
                self.objects.insert(r, Obj::Registry);
                for (n, i, v) in GLOBALS {
                    self.send(r, wl_registry::event::GLOBAL, vec![Arg::Uint(n), Arg::String(Some(i.into())), Arg::Uint(v)])?;
                }
            }
            ("wl_registry", "bind") => {
                let (n, want, version, id) = (u(0), a.get(1).cloned(), u(2), u(3));
                let Some(&(_, iface, max)) = GLOBALS.iter().find(|g| g.0 == n) else { return self.fail(m.object, 0, format!("no global {n}")) };
                if want != Some(Arg::String(Some(iface.into()))) || version == 0 || version > max {
                    return self.fail(m.object, 0, format!("bind {iface} version {version}"));
                }
                self.seen.bound.push(iface.into());
                self.versions.insert(id, version);
                let obj = match iface {
                    "wl_compositor" => Obj::Compositor,
                    "wl_shm" => Obj::Shm,
                    "wl_seat" => Obj::Seat,
                    "wl_output" => Obj::Output,
                    "xdg_wm_base" => Obj::WmBase,
                    // recorded only: subsurfaces and the clipboard come later
                    other => Obj::Other(other),
                };
                self.objects.insert(id, obj);
                match iface {
                    "wl_shm" => {
                        self.send(id, wl_shm::event::FORMAT, vec![Arg::Uint(wl_shm::format::ARGB8888)])?;
                        self.send(id, wl_shm::event::FORMAT, vec![Arg::Uint(wl_shm::format::XRGB8888)])?;
                    }
                    "wl_seat" => {
                        self.send(id, wl_seat::event::CAPABILITIES, vec![Arg::Uint(wl_seat::capability::POINTER | wl_seat::capability::KEYBOARD)])?;
                        if version >= 2 {
                            self.send(id, wl_seat::event::NAME, vec![Arg::String(Some("seat0".into()))])?;
                        }
                    }
                    "wl_output" => {
                        let s = self.screen;
                        self.send(id, wl_output::event::GEOMETRY, vec![Arg::Int(0), Arg::Int(0), Arg::Int(s.mm_width), Arg::Int(s.mm_height), Arg::Int(0), Arg::String(Some("Phai".into())), Arg::String(Some("screen".into())), Arg::Int(0)])?;
                        self.send(id, wl_output::event::MODE, vec![Arg::Uint(wl_output::mode::CURRENT | wl_output::mode::PREFERRED), Arg::Int(s.width), Arg::Int(s.height), Arg::Int(s.refresh_mhz)])?;
                        if version >= 2 {
                            self.send(id, wl_output::event::SCALE, vec![Arg::Int(1)])?;
                            self.send(id, wl_output::event::DONE, vec![])?;
                        }
                    }
                    _ => {}
                }
            }
            ("wl_compositor", "create_surface") => {
                self.objects.insert(u(0), Obj::Surface { pending: None, attached: false, frames: vec![] });
            }
            ("wl_shm", "create_pool") => {
                let size = int(2).max(0) as usize;
                let pool = Pool::map(fds[0], size)?;
                self.objects.insert(u(0), Obj::Pool(Rc::new(pool)));
            }
            ("wl_shm_pool", "create_buffer") => {
                let Some(Obj::Pool(p)) = self.objects.get(&m.object) else { return Ok(()) };
                let pool = p.clone();
                self.objects.insert(u(0), Obj::Buffer { pool, offset: int(1), width: int(2), height: int(3), stride: int(4), format: u(5) });
            }
            ("wl_shm_pool", "resize") => {
                if let Some(Obj::Pool(p)) = self.objects.get_mut(&m.object) {
                    // a fresh mapping of the same descriptor at the new size; the old one is dropped
                    let fd2 = unsafe_dup(p.fd)?;
                    let np = Pool::map(fd2, int(0).max(0) as usize)?;
                    *p = Rc::new(np);
                }
            }
            ("wl_surface", "attach") => {
                if let Some(Obj::Surface { pending, attached, .. }) = self.objects.get_mut(&m.object) {
                    *pending = if u(0) == 0 { None } else { Some(u(0)) };
                    *attached = true;
                }
            }
            ("wl_surface", "frame") => {
                let cb = u(0);
                self.objects.insert(cb, Obj::Callback);
                if let Some(Obj::Surface { frames, .. }) = self.objects.get_mut(&m.object) {
                    frames.push(cb);
                }
            }
            ("wl_surface", "commit") => self.commit(m.object)?,
            ("wl_surface", "destroy") => {
                self.pictures.remove(&m.object);
                self.changed = true;
            }
            ("xdg_wm_base", "get_xdg_surface") => {
                self.objects.insert(u(0), Obj::XdgSurface { surface: u(1), configured: false });
            }
            ("xdg_wm_base", "pong") => {}
            ("xdg_surface", "get_toplevel") => {
                let surface = match self.objects.get(&m.object) {
                    Some(Obj::XdgSurface { surface, .. }) => *surface,
                    _ => 0,
                };
                self.objects.insert(u(0), Obj::Toplevel { xdg: m.object });
                self.windows.push(Window { toplevel: u(0), surface, ..Default::default() });
                self.seen.toplevels += 1;
                self.changed = true;
            }
            ("xdg_surface", "ack_configure") => {
                self.seen.acked += 1;
                if let Some(Obj::XdgSurface { configured, .. }) = self.objects.get_mut(&m.object) {
                    *configured = true;
                }
            }
            ("xdg_surface", "set_window_geometry") => {
                let surface = match self.objects.get(&m.object) {
                    Some(Obj::XdgSurface { surface, .. }) => *surface,
                    _ => 0,
                };
                if let Some(w) = self.windows.iter_mut().find(|w| w.surface == surface) {
                    w.geometry = Some((int(0), int(1), int(2), int(3)));
                }
            }
            ("xdg_toplevel", "set_title") => {
                let t = text(0);
                self.seen.title = Some(t.clone());
                if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel == m.object) {
                    w.title = t;
                }
                self.changed = true;
            }
            ("xdg_toplevel", "set_app_id") => {
                let t = text(0);
                if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel == m.object) {
                    w.app_id = t;
                }
            }
            ("xdg_toplevel", "move") => self.asks.push((m.object, Ask::Move)),
            ("xdg_toplevel", "resize") => self.asks.push((m.object, Ask::Resize(u(2)))),
            ("xdg_toplevel", "set_maximized") => self.asks.push((m.object, Ask::Maximize(true))),
            ("xdg_toplevel", "unset_maximized") => self.asks.push((m.object, Ask::Maximize(false))),
            ("xdg_toplevel", "set_minimized") => self.asks.push((m.object, Ask::Minimize)),
            ("xdg_toplevel", "set_fullscreen") => self.asks.push((m.object, Ask::Fullscreen(true))),
            ("xdg_toplevel", "unset_fullscreen") => self.asks.push((m.object, Ask::Fullscreen(false))),
            ("xdg_toplevel", "destroy") => {
                self.windows.retain(|w| w.toplevel != m.object);
                self.changed = true;
            }
            ("wl_seat", "get_pointer") => {
                self.objects.insert(u(0), Obj::Pointer);
                let v = self.versions.get(&m.object).copied().unwrap_or(1);
                self.versions.insert(u(0), v);
            }
            ("wl_seat", "get_keyboard") => {
                let id = u(0);
                self.objects.insert(id, Obj::Keyboard);
                let v = self.versions.get(&m.object).copied().unwrap_or(1);
                self.versions.insert(id, v);
                match self.keymap {
                    Some((fd, size)) => self.send_fds(id, wl_keyboard::event::KEYMAP, vec![Arg::Uint(wl_keyboard::keymap_format::XKB_V1), Arg::Fd, Arg::Uint(size)], &[fd])?,
                    None => {
                        let null = std::fs::File::open("/dev/null")?;
                        self.send_fds(id, wl_keyboard::event::KEYMAP, vec![Arg::Uint(wl_keyboard::keymap_format::NO_KEYMAP), Arg::Fd, Arg::Uint(0)], &[null.as_raw_fd()])?;
                    }
                }
                if v >= 4 {
                    self.send(id, wl_keyboard::event::REPEAT_INFO, vec![Arg::Int(30), Arg::Int(400)])?;
                }
            }
            _ => {}
        }
        if destructor && m.object != 1 {
            self.objects.remove(&m.object);
            if m.object < 0xff00_0000 {
                self.send(1, wl_display::event::DELETE_ID, vec![Arg::Uint(m.object)])?;
            }
        }
        Ok(())
    }

    fn commit(&mut self, surface: u32) -> io::Result<()> {
        // an xdg surface's first commit asks for a configure (xdg-shell: the initial commit)
        let xdg = self.objects.iter().find_map(|(id, o)| match o {
            Obj::XdgSurface { surface: s, configured: false } if *s == surface => Some(*id),
            _ => None,
        });
        if let Some(x) = xdg {
            if let Some(t) = self.objects.iter().find_map(|(id, o)| matches!(o, Obj::Toplevel { xdg } if *xdg == x).then_some(*id)) {
                // 0 x 0: the client picks its own size; one state, activated
                if !self.configure_sent.contains(&t) {
                    self.configure_sent.push(t);
                    self.configure(t, 0, 0, &[xdg_toplevel::state::ACTIVATED])?;
                }
            }
        }
        let (buffer, frames) = match self.objects.get_mut(&surface) {
            Some(Obj::Surface { pending, attached, frames }) => {
                let b = if *attached { pending.take() } else { None };
                let was = *attached;
                *attached = false;
                (if was { Some(b) } else { None }, std::mem::take(frames))
            }
            _ => (None, vec![]),
        };
        match buffer {
            Some(Some(b)) => {
                if let Some(Obj::Buffer { pool, offset, width, height, stride, format }) = self.objects.get(&b) {
                    let (w, h, stride, format) = ((*width).max(0) as usize, (*height).max(0) as usize, (*stride).max(0) as usize, *format);
                    let mut lit = 0;
                    let mut pic = Picture { w, h, px: Vec::with_capacity(w * h) };
                    let sum = pool.bytes((*offset).max(0) as usize, stride * h).map(|bytes| {
                        for row in 0..h {
                            for x in 0..w {
                                let i = row * stride + x * 4;
                                let Some(p) = bytes.get(i..i + 4) else { break };
                                let mut v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                                if format == wl_shm::format::XRGB8888 {
                                    v |= 0xFF00_0000;
                                }
                                if v & 0x00FF_FFFF != 0 {
                                    lit += 1;
                                }
                                pic.px.push(v);
                            }
                        }
                        bytes.iter().fold(0u64, |s, &x| s.wrapping_mul(31).wrapping_add(x as u64))
                    });
                    pic.px.resize(w * h, 0);
                    self.seen.lit += lit;
                    self.seen.frames.push((w as i32, h as i32, sum.unwrap_or(0)));
                    self.pictures.insert(surface, pic);
                    self.committed.push(surface);
                    // the picture is copied: the client may draw into the buffer again
                    self.send(b, wl_buffer::event::RELEASE, vec![])?;
                }
            }
            Some(None) => {
                // a null buffer: the window is unmapped
                self.pictures.remove(&surface);
                self.changed = true;
            }
            None => {}
        }
        self.waiting_frames.extend(frames);
        Ok(())
    }

    /// After the screen is drawn: tells the client's frame callbacks it may draw the next frame.
    pub fn frame_done(&mut self) -> io::Result<()> {
        let t = self.now_ms();
        for cb in std::mem::take(&mut self.waiting_frames) {
            self.send(cb, wl_callback::event::DONE, vec![Arg::Uint(t)])?;
            self.objects.remove(&cb);
            self.send(1, wl_display::event::DELETE_ID, vec![Arg::Uint(cb)])?;
        }
        Ok(())
    }

    /// Whether frame callbacks wait for a repaint.
    pub fn wants_frame(&self) -> bool {
        !self.waiting_frames.is_empty()
    }

    /// Tells a toplevel its size (0 x 0: its own choice) and states (xdg_toplevel.state).
    pub fn configure(&mut self, toplevel: u32, w: i32, h: i32, states: &[u32]) -> io::Result<()> {
        let Some(Obj::Toplevel { xdg }) = self.objects.get(&toplevel) else { return Ok(()) };
        let xdg = *xdg;
        let s = self.next_serial();
        let arr: Vec<u8> = states.iter().flat_map(|v| v.to_ne_bytes()).collect();
        self.send(toplevel, xdg_toplevel::event::CONFIGURE, vec![Arg::Int(w), Arg::Int(h), Arg::Array(arr)])?;
        self.send(xdg, xdg_surface::event::CONFIGURE, vec![Arg::Uint(s)])
    }

    /// Asks a toplevel to close (the user pressed its close button).
    pub fn close(&mut self, toplevel: u32) -> io::Result<()> {
        if self.objects.contains_key(&toplevel) {
            self.send(toplevel, xdg_toplevel::event::CLOSE, vec![])?;
        }
        Ok(())
    }

    /// Checks the client is alive (xdg_wm_base.ping).
    pub fn ping(&mut self) -> io::Result<()> {
        let bases: Vec<u32> = self.objects.iter().filter(|(_, o)| matches!(o, Obj::WmBase)).map(|(k, _)| *k).collect();
        let s = self.next_serial();
        for b in bases {
            self.send(b, xdg_wm_base::event::PING, vec![Arg::Uint(s)])?;
        }
        Ok(())
    }

    fn of(&self, kind: fn(&Obj) -> bool) -> Vec<u32> {
        self.objects.iter().filter(|(_, o)| kind(o)).map(|(k, _)| *k).collect()
    }

    fn pointers(&self) -> Vec<u32> {
        self.of(|o| matches!(o, Obj::Pointer))
    }

    fn keyboards(&self) -> Vec<u32> {
        self.of(|o| matches!(o, Obj::Keyboard))
    }

    fn pointer_frame(&mut self, p: u32) -> io::Result<()> {
        if self.versions.get(&p).copied().unwrap_or(1) >= 5 {
            self.send(p, wl_pointer::event::FRAME, vec![])?;
        }
        Ok(())
    }

    /// The pointer came over `surface` at (x, y) in its coordinates.
    pub fn pointer_enter(&mut self, surface: u32, x: f64, y: f64) -> io::Result<()> {
        let s = self.next_serial();
        for p in self.pointers() {
            self.send(p, wl_pointer::event::ENTER, vec![Arg::Uint(s), Arg::Object(surface), Arg::Fixed(Fixed::from_f64(x)), Arg::Fixed(Fixed::from_f64(y))])?;
            self.pointer_frame(p)?;
        }
        Ok(())
    }

    pub fn pointer_leave(&mut self, surface: u32) -> io::Result<()> {
        let s = self.next_serial();
        for p in self.pointers() {
            self.send(p, wl_pointer::event::LEAVE, vec![Arg::Uint(s), Arg::Object(surface)])?;
            self.pointer_frame(p)?;
        }
        Ok(())
    }

    pub fn pointer_motion(&mut self, x: f64, y: f64) -> io::Result<()> {
        let t = self.now_ms();
        for p in self.pointers() {
            self.send(p, wl_pointer::event::MOTION, vec![Arg::Uint(t), Arg::Fixed(Fixed::from_f64(x)), Arg::Fixed(Fixed::from_f64(y))])?;
            self.pointer_frame(p)?;
        }
        Ok(())
    }

    /// A button (evdev code: BTN_LEFT 0x110) pressed or let go.
    pub fn pointer_button(&mut self, button: u32, pressed: bool) -> io::Result<()> {
        let (t, s) = (self.now_ms(), self.next_serial());
        for p in self.pointers() {
            self.send(p, wl_pointer::event::BUTTON, vec![Arg::Uint(s), Arg::Uint(t), Arg::Uint(button), Arg::Uint(pressed as u32)])?;
            self.pointer_frame(p)?;
        }
        Ok(())
    }

    /// The wheel: `v` steps of 15 (positive: down), vertical (0) or horizontal (1).
    pub fn pointer_axis(&mut self, axis: u32, v: f64) -> io::Result<()> {
        let t = self.now_ms();
        for p in self.pointers() {
            self.send(p, wl_pointer::event::AXIS, vec![Arg::Uint(t), Arg::Uint(axis), Arg::Fixed(Fixed::from_f64(v))])?;
            self.pointer_frame(p)?;
        }
        Ok(())
    }

    pub fn keyboard_enter(&mut self, surface: u32) -> io::Result<()> {
        let s = self.next_serial();
        for k in self.keyboards() {
            self.send(k, wl_keyboard::event::ENTER, vec![Arg::Uint(s), Arg::Object(surface), Arg::Array(vec![])])?;
        }
        Ok(())
    }

    pub fn keyboard_leave(&mut self, surface: u32) -> io::Result<()> {
        let s = self.next_serial();
        for k in self.keyboards() {
            self.send(k, wl_keyboard::event::LEAVE, vec![Arg::Uint(s), Arg::Object(surface)])?;
        }
        Ok(())
    }

    /// A key (evdev code) pressed or let go.
    pub fn key(&mut self, code: u32, pressed: bool) -> io::Result<()> {
        let (t, s) = (self.now_ms(), self.next_serial());
        for k in self.keyboards() {
            self.send(k, wl_keyboard::event::KEY, vec![Arg::Uint(s), Arg::Uint(t), Arg::Uint(code), Arg::Uint(pressed as u32)])?;
        }
        Ok(())
    }

    /// The modifier state, as XKB masks, and the layout group (0 English, 1 Thai...).
    pub fn modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) -> io::Result<()> {
        let s = self.next_serial();
        for k in self.keyboards() {
            self.send(k, wl_keyboard::event::MODIFIERS, vec![Arg::Uint(s), Arg::Uint(depressed), Arg::Uint(latched), Arg::Uint(locked), Arg::Uint(group)])?;
        }
        Ok(())
    }
}

fn unsafe_dup(fd: RawFd) -> io::Result<RawFd> {
    extern "C" {
        fn dup(fd: i32) -> i32;
    }
    // SAFETY: dup only makes a new descriptor for an open one.
    let n = unsafe { dup(fd) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(n)
}

/// A memory file holding `bytes` (memfd_create(2)), for a keymap every client maps.
pub fn memory_file(name: &str, bytes: &[u8]) -> io::Result<RawFd> {
    use std::io::Write;
    use std::os::unix::io::{FromRawFd, IntoRawFd};
    extern "C" {
        fn memfd_create(name: *const u8, flags: u32) -> i32;
    }
    let cname: Vec<u8> = name.bytes().chain([0]).collect();
    // SAFETY: a zero-terminated name; MFD_CLOEXEC (1).
    let fd = unsafe { memfd_create(cname.as_ptr(), 1) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor was just made and nothing else owns it.
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    f.write_all(bytes)?;
    Ok(f.into_raw_fd())
}
