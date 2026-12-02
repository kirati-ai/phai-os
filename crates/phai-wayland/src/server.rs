//! The compositor's side of one client (desktop/docs/plan.md stage 1): its objects, the globals it
//! may bind (wl_compositor, wl_shm, xdg_wm_base), shared memory pools mapped from the descriptors
//! it sends, surfaces with buffers, xdg toplevels with their configure, and frame callbacks. Every
//! request is read by the tables `build.rs` makes from the protocol XML; nothing is drawn to a
//! screen yet (stage 2): each commit's pixels are read and counted, which is what a test can check.

use crate::protocol::{interface, wl_buffer, wl_callback, wl_display, wl_registry, wl_shm, xdg_surface, xdg_toplevel};
use crate::socket;
use crate::{decode, encode, header, Arg, Message};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::io;
use std::os::unix::io::RawFd;
use std::os::unix::net::UnixStream;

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
    Buffer { pool: Rc<Pool>, offset: i32, width: i32, height: i32, stride: i32 },
    Surface { pending: Option<u32>, attached: bool, frames: Vec<u32>, committed: u32 },
    WmBase,
    XdgSurface { surface: u32, configured: bool },
    Toplevel { xdg: u32 },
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
            Obj::Other(n) => n,
        }
    }
}

/// The globals this compositor offers: (name, interface, version).
pub const GLOBALS: [(u32, &str, u32); 3] = [(1, "wl_compositor", 4), (2, "wl_shm", 1), (3, "xdg_wm_base", 1)];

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

pub struct Client {
    stream: UnixStream,
    inbuf: Vec<u8>,
    fds: VecDeque<RawFd>,
    objects: HashMap<u32, Obj>,
    serial: u32,
    start: std::time::Instant,
    pub seen: Seen,
    pub error: Option<String>,
}

impl Client {
    pub fn new(stream: UnixStream) -> Client {
        let mut objects = HashMap::new();
        objects.insert(1, Obj::Display);
        Client { stream, inbuf: Vec::new(), fds: VecDeque::new(), objects, serial: 0, start: std::time::Instant::now(), seen: Seen::default(), error: None }
    }

    fn send(&mut self, object: u32, opcode: u16, args: Vec<Arg>) -> io::Result<()> {
        let iface = self.objects.get(&object).map(|o| o.interface()).unwrap_or("wl_display");
        let desc = &interface(iface).ok_or_else(|| io::Error::other("no interface"))?.events[opcode as usize];
        let mut out = Vec::new();
        encode(&Message { object, opcode, args }, &desc.signature(), &mut out).map_err(|e| io::Error::other(format!("{e:?}")))?;
        socket::send(&self.stream, &out, &[])?;
        Ok(())
    }

    fn fail(&mut self, object: u32, code: u32, message: String) -> io::Result<()> {
        let _ = self.send(1, wl_display::event::ERROR, vec![Arg::Object(object), Arg::Uint(code), Arg::String(Some(message.clone()))]);
        self.error = Some(message);
        Ok(())
    }

    fn now_ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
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
                self.fail(1, wl_display::error::INVALID_OBJECT, format!("no object {object}"))?;
                return Ok(false);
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
                let obj = match iface {
                    "wl_compositor" => Obj::Compositor,
                    "wl_shm" => Obj::Shm,
                    _ => Obj::WmBase,
                };
                self.objects.insert(id, obj);
                if iface == "wl_shm" {
                    self.send(id, wl_shm::event::FORMAT, vec![Arg::Uint(wl_shm::format::ARGB8888)])?;
                    self.send(id, wl_shm::event::FORMAT, vec![Arg::Uint(wl_shm::format::XRGB8888)])?;
                }
            }
            ("wl_compositor", "create_surface") => {
                self.objects.insert(u(0), Obj::Surface { pending: None, attached: false, frames: vec![], committed: 0 });
            }
            ("wl_compositor", "create_region") => {
                self.objects.insert(u(0), Obj::Other("wl_region"));
            }
            ("wl_shm", "create_pool") => {
                let size = int(2).max(0) as usize;
                let pool = Pool::map(fds[0], size)?;
                self.objects.insert(u(0), Obj::Pool(Rc::new(pool)));
            }
            ("wl_shm_pool", "create_buffer") => {
                let Some(Obj::Pool(p)) = self.objects.get(&m.object) else { return Ok(()) };
                let pool = p.clone();
                self.objects.insert(u(0), Obj::Buffer { pool, offset: int(1), width: int(2), height: int(3), stride: int(4) });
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
            ("xdg_wm_base", "get_xdg_surface") => {
                self.objects.insert(u(0), Obj::XdgSurface { surface: u(1), configured: false });
            }
            ("xdg_wm_base", "pong") => {}
            ("xdg_surface", "get_toplevel") => {
                self.objects.insert(u(0), Obj::Toplevel { xdg: m.object });
                self.seen.toplevels += 1;
            }
            ("xdg_surface", "ack_configure") => {
                self.seen.acked += 1;
                if let Some(Obj::XdgSurface { configured, .. }) = self.objects.get_mut(&m.object) {
                    *configured = true;
                }
            }
            ("xdg_toplevel", "set_title") => {
                if let Some(Arg::String(t)) = a.first() {
                    self.seen.title = t.clone();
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
                self.serial += 1;
                let s = self.serial;
                // 0 x 0: the client picks its own size; one state, activated (4)
                self.send(t, xdg_toplevel::event::CONFIGURE, vec![Arg::Int(0), Arg::Int(0), Arg::Array(4u32.to_ne_bytes().to_vec())])?;
                self.send(x, xdg_surface::event::CONFIGURE, vec![Arg::Uint(s)])?;
            }
        }
        let (buffer, frames) = match self.objects.get_mut(&surface) {
            Some(Obj::Surface { pending, attached, frames, committed }) => {
                *committed += 1;
                let b = if *attached { pending.take() } else { None };
                *attached = false;
                (b, std::mem::take(frames))
            }
            _ => (None, vec![]),
        };
        if let Some(b) = buffer {
            if let Some(Obj::Buffer { pool, offset, width, height, stride }) = self.objects.get(&b) {
                let (width, height) = (*width, *height);
                let mut lit = 0;
                let sum = pool.bytes((*offset).max(0) as usize, ((*stride).max(0) * height.max(0)) as usize).map(|px| {
                    lit = px.chunks_exact(4).filter(|c| c[0] | c[1] | c[2] != 0).count() as u64;
                    px.iter().fold(0u64, |s, &x| s.wrapping_mul(31).wrapping_add(x as u64))
                });
                self.seen.lit += lit;
                self.seen.frames.push((width, height, sum.unwrap_or(0)));
                // the picture is taken: the client may draw into the buffer again
                self.send(b, wl_buffer::event::RELEASE, vec![])?;
            }
        }
        let t = self.now_ms();
        for cb in frames {
            self.send(cb, wl_callback::event::DONE, vec![Arg::Uint(t)])?;
            self.objects.remove(&cb);
            self.send(1, wl_display::event::DELETE_ID, vec![Arg::Uint(cb)])?;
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
