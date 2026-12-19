//! The compositor's side of one client (desktop/docs/plan.md stages 1-3): its objects, the globals
//! it may bind (wl_compositor, wl_shm, xdg_wm_base, wl_seat, wl_output), shared memory pools mapped
//! from the descriptors it sends, surfaces whose committed pictures are kept for the screen,
//! xdg toplevels (title, app id, window geometry, configure, move, resize, maximize, minimize,
//! close), frame callbacks answered after each repaint, and the pointer and keyboard (wl_seat).
//! Every request is read by the tables `build.rs` makes from the protocol XML.

use crate::protocol::{interface, org_kde_kwin_server_decoration as kwin, org_kde_kwin_server_decoration_manager as kwin_manager, wl_buffer, wl_callback, wl_data_device, wl_data_offer, wl_data_source, wl_display, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_surface, wp_fractional_scale_v1, xdg_popup, xdg_surface, xdg_toplevel, xdg_wm_base, zxdg_toplevel_decoration_v1};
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
    fn getsockopt(fd: i32, level: i32, name: i32, val: *mut u8, len: *mut u32) -> i32;
}

/// A shared memory pool, mapped read-only.
struct Pool {
    fd: RawFd,
    ptr: *mut u8,
    size: usize,
}

/// The size of the file behind a descriptor (fstat(2)), to know a pool is all there before it is
/// mapped and read: reading a mapping past the end of its file kills with SIGBUS.
fn file_size(fd: RawFd) -> io::Result<u64> {
    use std::os::unix::io::FromRawFd;
    // SAFETY: the descriptor is borrowed for the call; ManuallyDrop never closes it.
    let f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    Ok(f.metadata()?.len())
}

/// Reading a client's memory that it cuts short meanwhile (ftruncate(2) of its pool's file) is a
/// SIGBUS, which would end the whole display, the lock screen with it (the audit of 2026-12-10,
/// HIGH-05). While the compositor reads a pool ([`guarded`]), a SIGBUS inside that pool's mapping
/// puts zero pages over the mapping, so the reading goes on and finds zeros, and the client is
/// let go; a SIGBUS anywhere else kills as it always did. As libwayland's
/// wl_shm_buffer_begin_access does, from sigaction(2) and mmap(2).
mod bus {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    static START: AtomicUsize = AtomicUsize::new(0);
    static LEN: AtomicUsize = AtomicUsize::new(0);
    static HIT: AtomicBool = AtomicBool::new(false);
    static INSTALLED: std::sync::Once = std::sync::Once::new();

    /// struct sigaction as musl and glibc lay it out on x86_64 and aarch64: the handler, a
    /// 128-byte mask, the flags, the restorer (filled in by the C library's sigaction).
    #[repr(C)]
    struct SigAction {
        handler: usize,
        mask: [u64; 16],
        flags: i32,
        restorer: usize,
    }
    extern "C" {
        fn sigaction(sig: i32, act: *const SigAction, old: *mut SigAction) -> i32;
        fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    }
    const SIGBUS: i32 = 7;
    const SA_SIGINFO: i32 = 4;
    const PROT_READ: i32 = 1;
    const MAP_PRIVATE_FIXED_ANONYMOUS: i32 = 0x02 | 0x10 | 0x20;
    /// siginfo_t's si_addr: after si_signo, si_errno, si_code and padding (64-bit Linux).
    const SI_ADDR: usize = 16;

    extern "C" fn on_bus(_sig: i32, info: *const u8, _ctx: *mut u8) {
        // SAFETY: the kernel hands a siginfo_t; si_addr is a pointer-sized field at SI_ADDR.
        let addr = unsafe { (info.add(SI_ADDR) as *const usize).read_unaligned() };
        let (start, len) = (START.load(Ordering::SeqCst), LEN.load(Ordering::SeqCst));
        if len != 0 && addr >= start && addr - start < len {
            // SAFETY: the same pages the pool's mapping holds, replaced by zero ones (MAP_FIXED).
            let p = unsafe { mmap(start as *mut u8, len, PROT_READ, MAP_PRIVATE_FIXED_ANONYMOUS, -1, 0) };
            if p as usize == start {
                HIT.store(true, Ordering::SeqCst);
                return;
            }
        }
        // not a pool's: the default again, and the access that faulted kills as before
        let dfl = SigAction { handler: 0, mask: [0; 16], flags: 0, restorer: 0 };
        // SAFETY: sigaction with a valid struct; SIG_DFL is 0.
        unsafe { sigaction(SIGBUS, &dfl, std::ptr::null_mut()) };
    }

    fn install() {
        INSTALLED.call_once(|| {
            let act = SigAction { handler: on_bus as extern "C" fn(i32, *const u8, *mut u8) as usize, mask: [0; 16], flags: SA_SIGINFO, restorer: 0 };
            // SAFETY: sigaction with a valid struct and a handler of the SA_SIGINFO form.
            unsafe { sigaction(SIGBUS, &act, std::ptr::null_mut()) };
        });
    }

    /// Runs `read` with [start, start + len) guarded; true as well when the memory was cut short
    /// while it read (it read zeros from there on).
    pub fn guarded<T>(start: *mut u8, len: usize, read: impl FnOnce() -> T) -> (T, bool) {
        install();
        HIT.store(false, Ordering::SeqCst);
        LEN.store(0, Ordering::SeqCst);
        START.store(start as usize, Ordering::SeqCst);
        LEN.store(len, Ordering::SeqCst);
        let r = read();
        LEN.store(0, Ordering::SeqCst);
        (r, HIT.swap(false, Ordering::SeqCst))
    }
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
    /// Where a popup goes (xdg_positioner), as set so far.
    Positioner(Positioner),
    Popup { xdg: u32 },
    Subsurface,
    Decoration,
    /// GTK 3's way to ask for a frame, for this surface.
    KwinDecoration(u32),
    DataSource { mimes: Vec<String> },
    DataDevice,
    DataOffer,
    /// wp_viewport of a surface.
    Viewport { surface: u32 },
    /// wl_region: rectangles added (+) and taken away (-), in order.
    Region(Vec<(bool, i32, i32, i32, i32)>),
    Other(&'static str),
}

/// xdg_positioner's settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Positioner {
    pub w: i32,
    pub h: i32,
    pub anchor_rect: (i32, i32, i32, i32),
    pub anchor: u32,
    pub gravity: u32,
    pub offset: (i32, i32),
}

impl Positioner {
    /// The popup's place relative to its parent's window geometry (xdg-shell: the anchor point on
    /// the anchor rectangle, the popup on the gravity's side of it, then the offset).
    pub fn place(&self) -> (i32, i32) {
        let (ax, ay, aw, ah) = self.anchor_rect;
        let (cx, cy) = (ax + aw / 2, ay + ah / 2);
        let (px, py) = match self.anchor {
            1 => (cx, ay),
            2 => (cx, ay + ah),
            3 => (ax, cy),
            4 => (ax + aw, cy),
            5 => (ax, ay),
            6 => (ax, ay + ah),
            7 => (ax + aw, ay),
            8 => (ax + aw, ay + ah),
            _ => (cx, cy),
        };
        let (w, h) = (self.w, self.h);
        let (x, y) = match self.gravity {
            1 => (px - w / 2, py - h),
            2 => (px - w / 2, py),
            3 => (px - w, py - h / 2),
            4 => (px, py - h / 2),
            5 => (px - w, py - h),
            6 => (px - w, py),
            7 => (px, py - h),
            8 => (px, py),
            _ => (px - w / 2, py - h / 2),
        };
        (x + self.offset.0, y + self.offset.1)
    }
}

/// A popup (menu, list, tooltip) as the compositor draws it: on its parent surface's window
/// geometry at (x, y).
#[derive(Debug, Clone, Default)]
pub struct PopupView {
    pub popup: u32,
    pub surface: u32,
    pub parent: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub geometry: Option<(i32, i32, i32, i32)>,
    pub grab: bool,
}

/// A subsurface: `surface` drawn on `parent` at (x, y) of the parent's surface.
#[derive(Debug, Clone, Default)]
pub struct SubView {
    pub sub: u32,
    pub surface: u32,
    pub parent: u32,
    pub x: i32,
    pub y: i32,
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
            Obj::Positioner(_) => "xdg_positioner",
            Obj::Popup { .. } => "xdg_popup",
            Obj::Subsurface => "wl_subsurface",
            Obj::Decoration => "zxdg_toplevel_decoration_v1",
            Obj::KwinDecoration(_) => "org_kde_kwin_server_decoration",
            Obj::DataSource { .. } => "wl_data_source",
            Obj::DataDevice => "wl_data_device",
            Obj::DataOffer => "wl_data_offer",
            Obj::Region(_) => "wl_region",
            Obj::Viewport { .. } => "wp_viewport",
            Obj::Other(n) => n,
        }
    }
}

/// The globals this compositor offers: (name, interface, version).
pub const GLOBALS: [(u32, &str, u32); 11] = [(11, "org_kde_kwin_server_decoration_manager", 1), (10, "wp_fractional_scale_manager_v1", 1), (9, "wp_viewporter", 1), (1, "wl_compositor", 4), (2, "wl_shm", 1), (3, "xdg_wm_base", 2), (4, "wl_seat", 5), (5, "wl_output", 2), (6, "wl_subcompositor", 1), (7, "wl_data_device_manager", 3), (8, "zxdg_decoration_manager_v1", 1)];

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

/// A buffer's pixels as the screen takes them (premultiplied 0xAARRGGBB, `stride` bytes a row):
/// an XRGB buffer opaque whatever its top byte; with how many are not black and whether any is
/// see-through (ARGB with alpha below 255). Rows the bytes do not reach are left out.
pub fn read_pixels(bytes: &[u8], w: usize, h: usize, stride: usize, xrgb: bool) -> (Vec<u32>, u64, bool) {
    let mut px = Vec::with_capacity(w * h);
    let (mut lit, mut clear) = (0u64, false);
    'rows: for row in 0..h {
        for x in 0..w {
            let i = row * stride + x * 4;
            let Some(p) = bytes.get(i..i + 4) else { break 'rows };
            let mut v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            if xrgb {
                v |= 0xFF00_0000;
            } else if v >> 24 != 255 {
                clear = true;
            }
            if v & 0x00FF_FFFF != 0 {
                lit += 1;
            }
            px.push(v);
        }
    }
    (px, lit, clear)
}

/// A surface's committed picture: premultiplied ARGB (0xAARRGGBB), rows top to bottom.
#[derive(Debug, Clone, Default)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
    /// The buffer's scale (wl_surface.set_buffer_scale): `w` x `h` are its pixels, the surface is
    /// `w / scale` x `h / scale` units (desktop/docs/scaling.md step 3). 1 for most programs.
    pub scale: u32,
    /// The surface's size in units when a viewport says it (wp_viewport.set_destination): a
    /// buffer drawn at a fractional scale (wp_fractional_scale_v1, 150 %: 1.5x its units) kept
    /// with all its pixels, not resampled down.
    pub dest: Option<(usize, usize)>,
    /// Some pixel is not opaque (an ARGB buffer with alpha below 255): the program's window is
    /// see-through and the display draws frost behind it (phai-app's clear ground). An XRGB
    /// buffer (GTK, Wine) is never see-through, so nothing is frosted under it in vain.
    pub see_through: bool,
}

impl Picture {
    /// Its size in units (the surface's size).
    pub fn units(&self) -> (usize, usize) {
        if let Some(d) = self.dest {
            return d;
        }
        let s = self.scale.max(1) as usize;
        (self.w / s, self.h / s)
    }
}

/// The first id of toplevels the compositor makes up itself in a client's [`Client::windows`] (an
/// X window under Xwayland, which has a wl_surface but no xdg_toplevel): never a Wayland object id
/// (a client's are below 0xFF000000 and grow from 1; ids this high are not reached). What the
/// compositor asks of one ([`Client::configure`], [`Client::close`]) is kept in
/// [`Client::made_up`] for it to carry out its own way, never sent to the client.
pub const MADE_UP: u32 = 0xE000_0000;

/// What was asked of a made-up toplevel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MadeUp {
    Configure(u32, i32, i32, Vec<u32>),
    Close(u32),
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
    /// It asked Phai to draw its frame (xdg-decoration, server side); otherwise it draws its own
    /// (Wine, toolkits without the protocol) and Phai adds none, so frames never stack.
    pub framed: bool,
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
    /// In units, as programs lay out (the screen's pixels divided by `scale` when it is drawn larger).
    pub width: i32,
    pub height: i32,
    pub mm_width: i32,
    pub mm_height: i32,
    pub refresh_mhz: i32,
    /// wl_output.scale: buffers this many times larger are drawn pixel for pixel (2 at 125-200 %).
    pub scale: i32,
    /// The exact scale in 120ths (wp_fractional_scale_v1.preferred_scale: 150 % is 180).
    pub fraction: u32,
}

pub struct Client {
    stream: UnixStream,
    inbuf: Vec<u8>,
    fds: VecDeque<RawFd>,
    objects: HashMap<u32, Obj>,
    versions: HashMap<u32, u32>,
    serial: u32,
    start: std::time::Instant,
    /// The surfaces this program was told the pointer and the keyboard are on; None once it destroyed
    /// them. A leave naming a surface the program no longer has ends it (libwayland: "unknown object,
    /// message leave(uo)"; Firefox on the owner's Dell, 2026-12-19).
    pointer_on: Option<u32>,
    keys_on: Option<u32>,
    /// Surfaces whose program asked for Phai's frame by org_kde_kwin_server_decoration (true) or draws
    /// its own (false): GTK asks before the window is made.
    asked_frame: HashMap<u32, bool>,
    waiting_frames: Vec<u32>,
    configure_sent: Vec<u32>,
    screen: Screen,
    /// The XKB keymap given to keyboards: (descriptor, size with its closing zero).
    keymap: Option<(RawFd, u32)>,
    pub pictures: HashMap<u32, Picture>,
    /// Each surface's buffer scale (wl_surface.set_buffer_scale), by surface.
    buffer_scale: HashMap<u32, i32>,
    /// The wp_fractional_scale_v1 objects, told again when the scale changes.
    fractional: Vec<u32>,
    /// The pointer's picture this client asked for over its windows (wl_pointer.set_cursor):
    /// None until it asks (the compositor's arrow), Some(None) hidden, else its surface and
    /// hotspot. `cursor_changed` until the compositor looks.
    pub cursor: Option<Option<(u32, i32, i32)>>,
    pub cursor_changed: bool,
    pub windows: Vec<Window>,
    pub asks: Vec<(u32, Ask)>,
    /// Something to draw again (a new or gone window, a title).
    pub changed: bool,
    /// Surfaces with a new picture since the compositor last looked.
    pub committed: Vec<u32>,
    pub popups: Vec<PopupView>,
    pub subsurfaces: Vec<SubView>,
    /// The clipboard this client set: Some(None) when it cleared it (the compositor takes it).
    pub new_selection: Option<Option<(u32, Vec<String>)>>,
    /// Sources this client destroyed.
    pub sources_gone: Vec<u32>,
    /// What this client asked to read from the clipboard: (MIME type, the pipe to write it to).
    pub receives: Vec<(String, RawFd)>,
    next_server_id: u32,
    /// The highest id this client has made: a request to a missing id at or below it may be to one
    /// already destroyed (a race the protocol allows: skipped), one above it never existed (an
    /// error, invalid_object). One number, never a list that grows.
    high_id: u32,
    /// Where each surface takes input (wl_surface.set_input_region); absent: everywhere.
    pub input: HashMap<u32, Vec<(bool, i32, i32, i32, i32)>>,
    /// wp_viewport per surface: the part of the buffer (x, y, w, h; w < 0 for all) and the size
    /// it is shown at (w, h; 0 for the part's own size).
    viewports: HashMap<u32, ((f64, f64, f64, f64), (i32, i32))>,
    pub seen: Seen,
    pub error: Option<String>,
    /// What the compositor asked of toplevels it made up ([`MADE_UP`]), oldest first.
    pub made_up: Vec<MadeUp>,
}

impl Drop for Client {
    /// The descriptors a client sent that nothing took (HIGH-05): closed with it, so a program
    /// that comes and goes leaves none open in the display.
    fn drop(&mut self) {
        for fd in self.fds.drain(..) {
            socket::close_fd(fd);
        }
        for (_, fd) in self.receives.drain(..) {
            socket::close_fd(fd);
        }
    }
}

impl Client {
    /// The program's process, from its socket (SO_PEERCRED, socket(7) and unix(7): the pid of the
    /// process that connected); for บังคับปิดโปรแกรม.
    pub fn pid(&self) -> Option<i32> {
        use std::os::unix::io::AsRawFd;
        // struct ucred { pid_t pid; uid_t uid; gid_t gid; }; SOL_SOCKET 1, SO_PEERCRED 17
        let mut cred = [0u8; 12];
        let mut len = 12u32;
        // SAFETY: getsockopt(2) on our own socket, into a buffer of `len` bytes.
        let r = unsafe { getsockopt(self.stream.as_raw_fd(), 1, 17, cred.as_mut_ptr(), &mut len) };
        let pid = i32::from_ne_bytes([cred[0], cred[1], cred[2], cred[3]]);
        (r == 0 && len >= 4 && pid > 0).then_some(pid)
    }

    pub fn new(stream: UnixStream) -> Client {
        Client::with(stream, Screen { width: 1280, height: 800, mm_width: 340, mm_height: 210, refresh_mhz: 60_000, scale: 1, fraction: 120 }, None)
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
            pointer_on: None,
            keys_on: None,
            asked_frame: HashMap::new(),
            serial: 0,
            start: std::time::Instant::now(),
            waiting_frames: vec![],
            configure_sent: vec![],
            screen,
            keymap,
            pictures: HashMap::new(),
            buffer_scale: HashMap::new(),
            fractional: Vec::new(),
            cursor: None,
            cursor_changed: false,
            windows: vec![],
            asks: vec![],
            changed: false,
            committed: vec![],
            popups: vec![],
            subsurfaces: vec![],
            new_selection: None,
            sources_gone: vec![],
            receives: vec![],
            next_server_id: 0xff00_0000,
            high_id: 1,
            input: HashMap::new(),
            viewports: HashMap::new(),
            seen: Seen::default(),
            error: None,
            made_up: Vec::new(),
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
        if self.fds.len() > crate::MAX_QUEUED_FDS {
            // descriptors sent with no request to take them: a program filling the table (HIGH-05)
            self.fail(1, wl_display::error::IMPLEMENTATION, format!("more than {} descriptors waiting", crate::MAX_QUEUED_FDS))?;
            return Ok(false);
        }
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
                if object == 0 || object > self.high_id {
                    // an object this client never made (wayland.xml: wl_display.error invalid_object)
                    self.fail(1, wl_display::error::INVALID_OBJECT, format!("no object {object}"))?;
                    return Ok(false);
                }
                // a request to an object already gone (a race the protocol allows): skip it
                self.inbuf.drain(..size.max(8));
                continue;
            };
            let iface = obj.interface();
            let Some(desc) = interface(iface).and_then(|i| i.requests.get(opcode as usize)) else {
                self.fail(object, wl_display::error::INVALID_METHOD, format!("{iface} has no request {opcode}"))?;
                return Ok(false);
            };
            let (msg, used) = match decode(&self.inbuf, &desc.signature()) {
                Ok(d) => d,
                // bytes that are not this request (a string not ended, a null where none may be...):
                // told why before the connection ends, as the protocol asks
                Err(e) => {
                    self.fail(object, wl_display::error::INVALID_METHOD, format!("{iface}.{} unreadable: {e:?}", desc.name))?;
                    return Ok(false);
                }
            };
            self.inbuf.drain(..used);
            // each new object's id: not 0, the client's range (below 0xff000000), not in use
            for a in &msg.args {
                if let Arg::NewId(id) = *a {
                    if id == 0 || id >= 0xff00_0000 || self.objects.contains_key(&id) {
                        self.fail(object, wl_display::error::INVALID_OBJECT, format!("{iface}.{}: id {id} cannot be a new object", desc.name))?;
                        return Ok(false);
                    }
                    self.high_id = self.high_id.max(id);
                }
            }
            let mut fds = Vec::new();
            for a in &msg.args {
                if *a == Arg::Fd {
                    match self.fds.pop_front() {
                        Some(fd) => fds.push(fd),
                        None => {
                            self.fail(object, wl_display::error::INVALID_METHOD, format!("{iface}.{} wants a descriptor that did not come", desc.name))?;
                            return Ok(false);
                        }
                    }
                }
            }
            // a new object of an interface this compositor only records
            for (k, d) in desc.args.iter().enumerate() {
                if let (Some(Arg::NewId(id)), Some(i)) = (msg.args.get(k), d.interface) {
                    self.objects.entry(*id).or_insert(Obj::Other(i));
                }
            }
            // only these keep the descriptor they bring; any other request's is closed after it,
            // never left open for the life of the display (HIGH-05)
            let kept = matches!((iface, desc.name), ("wl_shm", "create_pool") | ("wl_data_offer", "receive"));
            let close_after = if kept { vec![] } else { fds.clone() };
            let handled = self.handle(iface, desc.name, desc.destructor, msg, fds);
            for fd in close_after {
                socket::close_fd(fd);
            }
            handled?;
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
                    "org_kde_kwin_server_decoration_manager" => {
                        self.send(id, kwin_manager::event::DEFAULT_MODE, vec![Arg::Uint(kwin_manager::mode::SERVER)])?;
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
                            self.send(id, wl_output::event::SCALE, vec![Arg::Int(s.scale.max(1))])?;
                            self.send(id, wl_output::event::DONE, vec![])?;
                        }
                    }
                    _ => {}
                }
            }
            ("wl_compositor", "create_surface") => {
                self.objects.insert(u(0), Obj::Surface { pending: None, attached: false, frames: vec![] });
            }
            ("wl_compositor", "create_region") => {
                self.objects.insert(u(0), Obj::Region(vec![]));
            }
            ("wl_region", "add") | ("wl_region", "subtract") => {
                let add = name == "add";
                if let Some(Obj::Region(v)) = self.objects.get_mut(&m.object) {
                    v.push((add, int(0), int(1), int(2), int(3)));
                }
            }
            // desktop/docs/scaling.md: the exact scale, so a program draws at 1.5x for 150 % and
            // says its size in units with a viewport
            ("wp_fractional_scale_manager_v1", "get_fractional_scale") => {
                let id = u(0);
                self.objects.insert(id, Obj::Other("wp_fractional_scale_v1"));
                self.fractional.push(id);
                let f = self.screen.fraction.max(120);
                self.send(id, wp_fractional_scale_v1::event::PREFERRED_SCALE, vec![Arg::Uint(f)])?;
            }
            ("wp_fractional_scale_v1", "destroy") => {
                self.fractional.retain(|&f| f != m.object);
            }
            ("wl_surface", "set_buffer_scale") => {
                self.buffer_scale.insert(m.object, int(0).clamp(1, 8));
            }
            ("wl_surface", "set_input_region") => {
                match self.objects.get(&u(0)) {
                    Some(Obj::Region(v)) => {
                        let v = v.clone();
                        self.input.insert(m.object, v);
                    }
                    _ => {
                        self.input.remove(&m.object);
                    }
                }
            }
            ("wp_viewporter", "get_viewport") => {
                self.objects.insert(u(0), Obj::Viewport { surface: u(1) });
                self.viewports.insert(u(1), ((-1.0, -1.0, -1.0, -1.0), (0, 0)));
            }
            ("wp_viewport", req) => {
                let surface = match self.objects.get(&m.object) {
                    Some(Obj::Viewport { surface }) => *surface,
                    _ => 0,
                };
                let fx = |i: usize| match a.get(i) {
                    Some(Arg::Fixed(f)) => f.to_f64(),
                    _ => -1.0,
                };
                let v = self.viewports.entry(surface).or_insert(((-1.0, -1.0, -1.0, -1.0), (0, 0)));
                match req {
                    "set_source" => v.0 = (fx(0), fx(1), fx(2), fx(3)),
                    "set_destination" => v.1 = (int(0).max(0), int(1).max(0)),
                    "destroy" => {
                        self.viewports.remove(&surface);
                    }
                    _ => {}
                }
            }
            ("wl_shm", "create_pool") => {
                let fd = fds[0];
                // a pool larger than its file would be a SIGBUS when read (HIGH-05): refused
                let size = int(2);
                let have = file_size(fd).unwrap_or(0);
                if size <= 0 || (size as u64) > have {
                    socket::close_fd(fd);
                    return self.fail(m.object, wl_shm::error::INVALID_STRIDE, format!("a pool of {size} bytes from a file of {have}"));
                }
                match Pool::map(fd, size as usize) {
                    Ok(pool) => {
                        self.objects.insert(u(0), Obj::Pool(Rc::new(pool)));
                    }
                    Err(e) => {
                        socket::close_fd(fd);
                        return self.fail(m.object, wl_shm::error::INVALID_FD, format!("the pool cannot be mapped: {e}"));
                    }
                }
            }
            ("wl_shm_pool", "create_buffer") => {
                let Some(Obj::Pool(p)) = self.objects.get(&m.object) else { return Ok(()) };
                let pool = p.clone();
                // inside its pool and no larger than the compositor takes (HIGH-05)
                if let Err(why) = crate::shm_buffer_fits(pool.size, int(1), int(2), int(3), int(4)) {
                    return self.fail(m.object, wl_shm::error::INVALID_STRIDE, format!("{why} ({} x {}, stride {}, offset {})", int(2), int(3), int(4), int(1)));
                }
                self.objects.insert(u(0), Obj::Buffer { pool, offset: int(1), width: int(2), height: int(3), stride: int(4), format: u(5) });
            }
            ("wl_shm_pool", "resize") => {
                let Some(Obj::Pool(p)) = self.objects.get(&m.object) else { return Ok(()) };
                let fd = p.fd;
                let (old, size) = (p.size, int(0));
                // a pool only grows (wayland.xml), and only within its file
                let have = file_size(fd).unwrap_or(0);
                if size < 0 || (size as usize) < old || (size as u64) > have {
                    return self.fail(m.object, wl_shm::error::INVALID_STRIDE, format!("a pool of {old} bytes resized to {size}, its file {have}"));
                }
                // a fresh mapping of the same descriptor at the new size; the old one is dropped
                // when its last buffer is
                let fd2 = unsafe_dup(fd)?;
                match Pool::map(fd2, size as usize) {
                    Ok(np) => {
                        if let Some(Obj::Pool(p)) = self.objects.get_mut(&m.object) {
                            *p = Rc::new(np);
                        }
                    }
                    Err(e) => {
                        socket::close_fd(fd2);
                        return self.fail(m.object, wl_shm::error::INVALID_FD, format!("the pool cannot be mapped again: {e}"));
                    }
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
                let framed = self.asked_frame.get(&surface).copied().unwrap_or(false);
                self.windows.push(Window { toplevel: u(0), surface, framed, ..Default::default() });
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
                if let Some(p) = self.popups.iter_mut().find(|p| p.surface == surface) {
                    p.geometry = Some((int(0), int(1), int(2), int(3)));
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
            ("xdg_wm_base", "create_positioner") => {
                self.objects.insert(u(0), Obj::Positioner(Positioner::default()));
            }
            ("xdg_positioner", req) => {
                if let Some(Obj::Positioner(p)) = self.objects.get_mut(&m.object) {
                    match req {
                        "set_size" => (p.w, p.h) = (int(0), int(1)),
                        "set_anchor_rect" => p.anchor_rect = (int(0), int(1), int(2), int(3)),
                        "set_anchor" => p.anchor = u(0),
                        "set_gravity" => p.gravity = u(0),
                        "set_offset" => p.offset = (int(0), int(1)),
                        _ => {}
                    }
                }
            }
            ("xdg_surface", "get_popup") => {
                let surface = match self.objects.get(&m.object) {
                    Some(Obj::XdgSurface { surface, .. }) => *surface,
                    _ => 0,
                };
                let parent = match self.objects.get(&u(1)) {
                    Some(Obj::XdgSurface { surface, .. }) => *surface,
                    _ => 0,
                };
                let pos = match self.objects.get(&u(2)) {
                    Some(Obj::Positioner(p)) => *p,
                    _ => Positioner::default(),
                };
                let (x, y) = pos.place();
                self.objects.insert(u(0), Obj::Popup { xdg: m.object });
                self.popups.push(PopupView { popup: u(0), surface, parent, x, y, w: pos.w, h: pos.h, geometry: None, grab: false });
                self.changed = true;
            }
            ("xdg_popup", "grab") => {
                if let Some(p) = self.popups.iter_mut().find(|p| p.popup == m.object) {
                    p.grab = true;
                }
            }
            ("xdg_popup", "destroy") => {
                self.popups.retain(|p| p.popup != m.object);
                self.changed = true;
            }
            ("wl_subcompositor", "get_subsurface") => {
                self.objects.insert(u(0), Obj::Subsurface);
                self.subsurfaces.push(SubView { sub: u(0), surface: u(1), parent: u(2), x: 0, y: 0 });
                self.changed = true;
            }
            ("wl_subsurface", "set_position") => {
                if let Some(v) = self.subsurfaces.iter_mut().find(|v| v.sub == m.object) {
                    (v.x, v.y) = (int(0), int(1));
                }
                self.changed = true;
            }
            ("wl_subsurface", "destroy") => {
                self.subsurfaces.retain(|v| v.sub != m.object);
                self.changed = true;
            }
            ("zxdg_decoration_manager_v1", "get_toplevel_decoration") => {
                // Phai draws every frame: always server side
                self.objects.insert(u(0), Obj::Decoration);
                let top = u(1);
                if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel == top) {
                    w.framed = true;
                }
                self.changed = true;
                self.send(u(0), zxdg_toplevel_decoration_v1::event::CONFIGURE, vec![Arg::Uint(zxdg_toplevel_decoration_v1::mode::SERVER_SIDE)])?;
            }
            ("zxdg_toplevel_decoration_v1", "set_mode") | ("zxdg_toplevel_decoration_v1", "unset_mode") => {
                self.send(m.object, zxdg_toplevel_decoration_v1::event::CONFIGURE, vec![Arg::Uint(zxdg_toplevel_decoration_v1::mode::SERVER_SIDE)])?;
            }
            ("org_kde_kwin_server_decoration_manager", "create") => {
                self.objects.insert(u(0), Obj::KwinDecoration(u(1)));
                self.frame_asked(u(1), Some(true));
                self.send(u(0), kwin::event::MODE, vec![Arg::Uint(kwin::mode::SERVER)])?;
            }
            ("org_kde_kwin_server_decoration", "request_mode") => {
                // a program that draws its own title bar (GTK's header bars) says so and keeps it
                let server = u(0) == kwin::mode::SERVER;
                if let Some(Obj::KwinDecoration(s)) = self.objects.get(&m.object) {
                    let s = *s;
                    self.frame_asked(s, Some(server));
                }
                self.send(m.object, kwin::event::MODE, vec![Arg::Uint(if server { kwin::mode::SERVER } else { kwin::mode::CLIENT })])?;
            }
            ("org_kde_kwin_server_decoration", "release") => {
                if let Some(Obj::KwinDecoration(s)) = self.objects.get(&m.object) {
                    let s = *s;
                    self.frame_asked(s, None);
                }
            }
            ("wl_data_device_manager", "create_data_source") => {
                self.objects.insert(u(0), Obj::DataSource { mimes: vec![] });
            }
            ("wl_data_device_manager", "get_data_device") => {
                self.objects.insert(u(0), Obj::DataDevice);
            }
            ("wl_data_source", "offer") => {
                let t = text(0);
                if let Some(Obj::DataSource { mimes }) = self.objects.get_mut(&m.object) {
                    mimes.push(t);
                }
            }
            ("wl_data_source", "destroy") => self.sources_gone.push(m.object),
            ("wl_data_device", "set_selection") => {
                let src = u(0);
                let mimes = match self.objects.get(&src) {
                    Some(Obj::DataSource { mimes }) => Some(mimes.clone()),
                    _ => None,
                };
                self.new_selection = Some(mimes.map(|ms| (src, ms)));
            }
            ("wl_data_offer", "receive") => {
                if let Some(&fd) = fds.first() {
                    self.receives.push((text(0), fd));
                }
            }
            ("wl_pointer", "set_cursor") => {
                // serial, surface (or none: hidden), hotspot x, y (wayland.xml, wl_pointer.set_cursor)
                let surface = u(1);
                self.cursor = Some(if surface == 0 { None } else { Some((surface, int(2), int(3))) });
                self.cursor_changed = true;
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
            self.asked_frame.remove(&m.object);
            if self.pointer_on == Some(m.object) {
                self.pointer_on = None;
            }
            if self.keys_on == Some(m.object) {
                self.keys_on = None;
            }
            if m.object < 0xff00_0000 {
                self.send(1, wl_display::event::DELETE_ID, vec![Arg::Uint(m.object)])?;
            }
        }
        Ok(())
    }

    /// `surface`'s program asked for Phai's frame, for its own, or takes back what it asked (None).
    fn frame_asked(&mut self, surface: u32, server: Option<bool>) {
        match server {
            Some(on) => self.asked_frame.insert(surface, on),
            None => self.asked_frame.remove(&surface),
        };
        if let Some(w) = self.windows.iter_mut().find(|w| w.surface == surface) {
            w.framed = server == Some(true);
        }
        self.changed = true;
    }

    fn commit(&mut self, surface: u32) -> io::Result<()> {
        // an xdg surface's first commit asks for a configure (xdg-shell: the initial commit)
        let xdg = self.objects.iter().find_map(|(id, o)| match o {
            Obj::XdgSurface { surface: s, configured: false } if *s == surface => Some(*id),
            _ => None,
        });
        if let Some(x) = xdg {
            if let Some(p) = self.objects.iter().find_map(|(id, o)| matches!(o, Obj::Popup { xdg } if *xdg == x).then_some(*id)) {
                if !self.configure_sent.contains(&p) {
                    self.configure_sent.push(p);
                    let v = self.popups.iter().find(|v| v.popup == p).cloned().unwrap_or_default();
                    self.send(p, xdg_popup::event::CONFIGURE, vec![Arg::Int(v.x), Arg::Int(v.y), Arg::Int(v.w.max(1)), Arg::Int(v.h.max(1))])?;
                    let s = self.next_serial();
                    self.send(x, xdg_surface::event::CONFIGURE, vec![Arg::Uint(s)])?;
                }
            }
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
                    if !crate::picture_fits(w, h) {
                        // create_buffer refuses these; kept here too, so no path allocates them
                        return self.fail(b, wl_shm::error::INVALID_STRIDE, format!("a buffer of {w} x {h}"));
                    }
                    let mut lit = 0;
                    let scale = self.buffer_scale.get(&surface).copied().unwrap_or(1).max(1) as u32;
                    let mut pic = Picture { w, h, px: Vec::with_capacity(w * h), scale, dest: None, see_through: false };
                    let xrgb = format == wl_shm::format::XRGB8888;
                    let off = (*offset).max(0) as usize;
                    // the file cut short since the pool was made: told, not read (HIGH-05)
                    let need = (off + stride * h) as u64;
                    if file_size(pool.fd).is_ok_and(|n| n < need.min(pool.size as u64)) {
                        return self.fail(b, wl_shm::error::INVALID_FD, "the buffer's file was cut short".into());
                    }
                    // and cut short while it is read: zeros read, the client let go
                    let (sum, cut) = bus::guarded(pool.ptr, pool.size, || {
                        pool.bytes(off, stride * h).map(|bytes| {
                            let (px, l, clear) = read_pixels(bytes, w, h, stride, xrgb);
                            (pic.px, lit, pic.see_through) = (px, l, clear);
                            bytes.iter().fold(0u64, |s, &x| s.wrapping_mul(31).wrapping_add(x as u64))
                        })
                    });
                    if cut {
                        return self.fail(b, wl_shm::error::INVALID_FD, "the buffer's file was cut short while it was read".into());
                    }
                    // a buffer shorter than it says is padded with clear pixels
                    if pic.px.len() < w * h {
                        pic.px.resize(w * h, 0);
                        pic.see_through |= !xrgb;
                    }
                    // wp_viewport: a part of the buffer, shown at another size (nearest pixel)
                    if let Some(&((sx, sy, sw, sh), (dw, dh))) = self.viewports.get(&surface) {
                        let (sx, sy, sw, sh) = if sw > 0.0 && sh > 0.0 { (sx.max(0.0), sy.max(0.0), sw, sh) } else { (0.0, 0.0, w as f64, h as f64) };
                        let (dw, dh) = if dw > 0 && dh > 0 { (dw as usize, dh as usize) } else { (sw.round() as usize, sh.round() as usize) };
                        // a destination larger than the limits is no viewport at all (HIGH-05)
                        let (dw, dh) = if crate::picture_fits(dw, dh) { (dw, dh) } else { (w, h) };
                        let whole = sx == 0.0 && sy == 0.0 && (sw - w as f64).abs() < 0.5 && (sh - h as f64).abs() < 0.5;
                        if whole && (dw, dh) != (w, h) {
                            pic.dest = Some((dw, dh));
                        } else if (dw, dh) != (w, h) || sx != 0.0 || sy != 0.0 {
                            // a viewport's size is in units: resampled to it, scale 1
                            let mut out = Picture { w: dw, h: dh, px: vec![0; dw * dh], scale: 1, dest: None, see_through: pic.see_through };
                            for oy in 0..dh {
                                let iy = ((sy + (oy as f64 + 0.5) * sh / dh as f64) as usize).min(h.saturating_sub(1));
                                for ox in 0..dw {
                                    let ix = ((sx + (ox as f64 + 0.5) * sw / dw as f64) as usize).min(w.saturating_sub(1));
                                    out.px[oy * dw + ox] = pic.px.get(iy * w + ix).copied().unwrap_or(0);
                                }
                            }
                            pic = out;
                        }
                    }
                    self.seen.lit += lit;
                    self.seen.frames.push((w as i32, h as i32, sum.unwrap_or(0)));
                    // its first picture: the surface is on the screen; it hears which output (and
                    // so its scale), as foot and GTK choose their buffer scale from it
                    let first = !self.pictures.contains_key(&surface);
                    self.pictures.insert(surface, pic);
                    self.committed.push(surface);
                    if first {
                        let outputs: Vec<u32> = self.objects.iter().filter(|(_, o)| matches!(o, Obj::Output)).map(|(id, _)| *id).collect();
                        for o in outputs {
                            self.send(surface, wl_surface::event::ENTER, vec![Arg::Object(o)])?;
                        }
                    }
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

    /// The screen changed size: every wl_output this client bound hears its new mode (wl_output
    /// version 2: mode, then done), and the client's later binds get it too.
    pub fn screen_changed(&mut self, s: Screen) -> io::Result<()> {
        self.screen = s;
        let outputs: Vec<u32> = self.objects.iter().filter(|(_, o)| matches!(o, Obj::Output)).map(|(id, _)| *id).collect();
        for id in outputs {
            self.send(id, wl_output::event::MODE, vec![Arg::Uint(wl_output::mode::CURRENT | wl_output::mode::PREFERRED), Arg::Int(s.width), Arg::Int(s.height), Arg::Int(s.refresh_mhz)])?;
            if self.versions.get(&id).copied().unwrap_or(1) >= 2 {
                self.send(id, wl_output::event::SCALE, vec![Arg::Int(s.scale.max(1))])?;
                self.send(id, wl_output::event::DONE, vec![])?;
            }
        }
        for id in self.fractional.clone() {
            self.send(id, wp_fractional_scale_v1::event::PREFERRED_SCALE, vec![Arg::Uint(s.fraction.max(120))])?;
        }
        Ok(())
    }

    /// Tells a toplevel its size (0 x 0: its own choice) and states (xdg_toplevel.state).
    pub fn configure(&mut self, toplevel: u32, w: i32, h: i32, states: &[u32]) -> io::Result<()> {
        if toplevel >= MADE_UP && !self.objects.contains_key(&toplevel) {
            self.made_up.push(MadeUp::Configure(toplevel, w, h, states.to_vec()));
            return Ok(());
        }
        let Some(Obj::Toplevel { xdg }) = self.objects.get(&toplevel) else { return Ok(()) };
        let xdg = *xdg;
        let s = self.next_serial();
        let arr: Vec<u8> = states.iter().flat_map(|v| v.to_ne_bytes()).collect();
        self.send(toplevel, xdg_toplevel::event::CONFIGURE, vec![Arg::Int(w), Arg::Int(h), Arg::Array(arr)])?;
        self.send(xdg, xdg_surface::event::CONFIGURE, vec![Arg::Uint(s)])
    }

    /// Asks a toplevel to close (the user pressed its close button).
    pub fn close(&mut self, toplevel: u32) -> io::Result<()> {
        if toplevel >= MADE_UP && !self.objects.contains_key(&toplevel) {
            self.made_up.push(MadeUp::Close(toplevel));
            return Ok(());
        }
        if self.objects.contains_key(&toplevel) {
            self.send(toplevel, xdg_toplevel::event::CLOSE, vec![])?;
        }
        Ok(())
    }

    /// A new keyboard layout: every keyboard of this client gets the new keymap.
    pub fn new_keymap(&mut self, fd: RawFd, size: u32) -> io::Result<()> {
        self.keymap = Some((fd, size));
        for k in self.keyboards() {
            self.send_fds(k, wl_keyboard::event::KEYMAP, vec![Arg::Uint(wl_keyboard::keymap_format::XKB_V1), Arg::Fd, Arg::Uint(size)], &[fd])?;
        }
        Ok(())
    }

    /// Closes a popup (a click outside it, xdg_popup.popup_done).
    pub fn popup_done(&mut self, popup: u32) -> io::Result<()> {
        if self.objects.contains_key(&popup) {
            self.send(popup, xdg_popup::event::POPUP_DONE, vec![])?;
        }
        Ok(())
    }

    fn server_id(&mut self) -> u32 {
        self.next_server_id += 1;
        self.next_server_id
    }

    /// Tells this client what is on the clipboard (its MIME types), or that nothing is.
    pub fn offer_selection(&mut self, mimes: Option<&[String]>) -> io::Result<()> {
        let devices: Vec<u32> = self.objects.iter().filter(|(_, o)| matches!(o, Obj::DataDevice)).map(|(k, _)| *k).collect();
        for d in devices {
            match mimes {
                Some(ms) => {
                    let offer = self.server_id();
                    self.objects.insert(offer, Obj::DataOffer);
                    self.send(d, wl_data_device::event::DATA_OFFER, vec![Arg::NewId(offer)])?;
                    for mt in ms {
                        self.send(offer, wl_data_offer::event::OFFER, vec![Arg::String(Some(mt.clone()))])?;
                    }
                    self.send(d, wl_data_device::event::SELECTION, vec![Arg::Object(offer)])?;
                }
                None => self.send(d, wl_data_device::event::SELECTION, vec![Arg::Object(0)])?,
            }
        }
        Ok(())
    }

    /// Asks this client's clipboard source to write `mime` into `fd` (which the caller closes).
    pub fn source_send(&mut self, source: u32, mime: &str, fd: RawFd) -> io::Result<()> {
        if self.objects.contains_key(&source) {
            self.send_fds(source, wl_data_source::event::SEND, vec![Arg::String(Some(mime.to_string())), Arg::Fd], &[fd])?;
        }
        Ok(())
    }

    /// This client's clipboard source was replaced by another's.
    pub fn source_cancelled(&mut self, source: u32) -> io::Result<()> {
        if self.objects.contains_key(&source) {
            self.send(source, wl_data_source::event::CANCELLED, vec![])?;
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
        if !self.has_surface(surface) {
            return Ok(());
        }
        self.pointer_on = Some(surface);
        let s = self.next_serial();
        for p in self.pointers() {
            self.send(p, wl_pointer::event::ENTER, vec![Arg::Uint(s), Arg::Object(surface), Arg::Fixed(Fixed::from_f64(x)), Arg::Fixed(Fixed::from_f64(y))])?;
            self.pointer_frame(p)?;
        }
        Ok(())
    }

    /// Whether the program was told the pointer is on `surface`, and still has it. An id used again
    /// for a new surface is not: it needs an enter of its own.
    pub fn pointer_is_on(&self, surface: u32) -> bool {
        self.pointer_on == Some(surface)
    }

    fn has_surface(&self, surface: u32) -> bool {
        matches!(self.objects.get(&surface), Some(Obj::Surface { .. }))
    }

    pub fn pointer_leave(&mut self, surface: u32) -> io::Result<()> {
        if self.pointer_on != Some(surface) {
            return Ok(());
        }
        self.pointer_on = None;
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
        if !self.has_surface(surface) {
            return Ok(());
        }
        self.keys_on = Some(surface);
        let s = self.next_serial();
        for k in self.keyboards() {
            self.send(k, wl_keyboard::event::ENTER, vec![Arg::Uint(s), Arg::Object(surface), Arg::Array(vec![])])?;
        }
        Ok(())
    }

    pub fn keyboard_leave(&mut self, surface: u32) -> io::Result<()> {
        if self.keys_on != Some(surface) {
            return Ok(());
        }
        self.keys_on = None;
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

/// Whether a surface with input region `r` (None: the whole surface) takes input at (x, y): the
/// rectangles in order, each added or taken away.
pub fn takes_input(r: Option<&Vec<(bool, i32, i32, i32, i32)>>, x: i32, y: i32) -> bool {
    let Some(r) = r else { return true };
    let mut inside = false;
    for &(add, rx, ry, rw, rh) in r {
        if x >= rx && y >= ry && x < rx + rw && y < ry + rh {
            inside = add;
        }
    }
    inside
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popups_go_where_the_positioner_says() {
        // a menu under a button at (10, 20) 80 x 30: anchor bottom-left, gravity bottom-right
        let p = Positioner { w: 200, h: 150, anchor_rect: (10, 20, 80, 30), anchor: 6, gravity: 8, offset: (0, 2) };
        assert_eq!(p.place(), (10, 52));
        // a tooltip centred above a point
        let t = Positioner { w: 100, h: 20, anchor_rect: (300, 100, 1, 1), anchor: 1, gravity: 1, offset: (0, 0) };
        assert_eq!(t.place(), (250, 80));
        assert_eq!(Positioner { w: 10, h: 10, anchor_rect: (0, 0, 20, 20), ..Default::default() }.place(), (5, 5));
    }

    /// HIGH-05: a client that cuts its pool's file short while the compositor reads it costs the
    /// compositor nothing (zeros read, `cut` said), where before the SIGBUS ended the display.
    #[test]
    fn a_pool_cut_short_while_read_is_not_a_crash() {
        extern "C" {
            fn ftruncate(fd: i32, len: i64) -> i32;
        }
        let size = 64 * 4096;
        let fd = memory_file("pool", &vec![0xAB; size]).unwrap();
        assert_eq!(file_size(fd).unwrap(), size as u64);
        let pool = Pool::map(unsafe_dup(fd).unwrap(), size).unwrap();
        let (sum, cut) = bus::guarded(pool.ptr, pool.size, || pool.bytes(0, size).unwrap().iter().map(|&b| b as u64).sum::<u64>());
        assert_eq!((sum, cut), (0xAB * size as u64, false));
        // SAFETY: the test's own memory file
        assert_eq!(unsafe { ftruncate(fd, 0) }, 0);
        let (sum, cut) = bus::guarded(pool.ptr, pool.size, || pool.bytes(0, size).unwrap().iter().map(|&b| b as u64).sum::<u64>());
        assert!(cut, "the cut was seen");
        assert_eq!(sum, 0, "zeros were read where the file had gone");
        drop(pool);
        socket::close_fd(fd);
    }

    /// The client's side of a conversation: requests by name, events read back by interface.
    struct Peer {
        s: UnixStream,
        names: HashMap<u32, &'static str>,
    }

    impl Peer {
        fn new(s: UnixStream) -> Peer {
            s.set_nonblocking(true).unwrap();
            Peer { s, names: HashMap::from([(1, "wl_display")]) }
        }

        fn req(&mut self, obj: u32, name: &str, args: Vec<Arg>, fds: &[RawFd]) {
            let iface = interface(self.names[&obj]).unwrap();
            let (op, d) = iface.requests.iter().enumerate().find(|(_, d)| d.name == name).unwrap();
            // new objects take the interface the protocol names (bind: the one asked for)
            for (k, ad) in d.args.iter().enumerate() {
                if let (Some(Arg::NewId(id)), Some(i)) = (args.get(k), ad.interface) {
                    self.names.insert(*id, i);
                }
            }
            if name == "bind" {
                if let (Some(Arg::String(Some(i))), Some(Arg::NewId(id))) = (args.get(1), args.get(3)) {
                    self.names.insert(*id, interface(i).unwrap().name);
                }
            }
            let mut out = vec![];
            encode(&Message { object: obj, opcode: op as u16, args }, &d.signature(), &mut out).unwrap();
            socket::send(&self.s, &out, fds).unwrap();
        }

        /// Every event waiting: (object, its interface's event name, arguments).
        fn events(&mut self) -> Vec<(u32, &'static str, Vec<Arg>)> {
            let (mut bytes, mut buf, mut fds) = (vec![], [0u8; 65536], vec![]);
            while let Ok(n) = socket::recv(&self.s, &mut buf, &mut fds) {
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&buf[..n]);
            }
            for fd in fds {
                socket::close_fd(fd);
            }
            let mut out = vec![];
            while let Ok((obj, op, size)) = header(&bytes) {
                let d = &interface(self.names[&obj]).unwrap().events[op as usize];
                let (m, _) = decode(&bytes, &d.signature()).unwrap();
                out.push((obj, d.name, m.args));
                bytes.drain(..size);
            }
            out
        }
    }

    /// Everything the program has sent handled, as phai-display does each time the socket can be
    /// read (bytes sent with a descriptor come as a piece of their own); false: it left or was ended.
    fn pump(s: &mut Client) -> bool {
        #[repr(C)]
        struct PollFd {
            fd: i32,
            events: i16,
            revents: i16,
        }
        extern "C" {
            fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
        }
        loop {
            let mut p = PollFd { fd: s.fd(), events: 1, revents: 0 };
            // SAFETY: one pollfd, ours
            if unsafe { poll(&mut p, 1, 50) } <= 0 {
                return true;
            }
            match s.read() {
                Ok(true) => {}
                _ => return false,
            }
        }
    }

    fn pair() -> (Peer, Client) {
        let (a, b) = UnixStream::pair().unwrap();
        (Peer::new(a), Client::new(b))
    }

    /// GTK 3's way to a frame: asked for the surface before its window is made (Firefox with its title
    /// bar), or declined (a header bar of its own); changed while open; a surface's id used again
    /// asks anew.
    #[test]
    fn gtk_asks_for_phai_s_frame() {
        let (mut c, mut s) = pair();
        c.req(1, "get_registry", vec![Arg::NewId(2)], &[]);
        let num = |name: &str| GLOBALS.iter().find(|g| g.1 == name).unwrap().0;
        for (name, v, id) in [("wl_compositor", 4, 4), ("xdg_wm_base", 2, 5), ("org_kde_kwin_server_decoration_manager", 1, 6)] {
            c.req(2, "bind", vec![Arg::Uint(num(name)), Arg::String(Some(name.into())), Arg::Uint(v), Arg::NewId(id)], &[]);
        }
        let window = |c: &mut Peer, surface: u32, deco: u32, mode: u32| {
            c.req(4, "create_surface", vec![Arg::NewId(surface)], &[]);
            c.req(6, "create", vec![Arg::NewId(deco), Arg::Object(surface)], &[]);
            c.req(deco, "request_mode", vec![Arg::Uint(mode)], &[]);
            c.req(5, "get_xdg_surface", vec![Arg::NewId(deco + 1), Arg::Object(surface)], &[]);
            c.req(deco + 1, "get_toplevel", vec![Arg::NewId(deco + 2)], &[]);
        };
        window(&mut c, 10, 11, kwin::mode::SERVER);
        window(&mut c, 20, 21, kwin::mode::CLIENT);
        assert!(pump(&mut s));
        let ev = c.events();
        assert!(ev.iter().any(|e| e.1 == "default_mode" && e.2 == vec![Arg::Uint(2)]));
        let framed = |s: &Client, surface: u32| s.windows.iter().find(|w| w.surface == surface).unwrap().framed;
        assert!(framed(&s, 10) && !framed(&s, 20));
        c.req(11, "request_mode", vec![Arg::Uint(kwin::mode::CLIENT)], &[]);
        c.req(21, "request_mode", vec![Arg::Uint(kwin::mode::SERVER)], &[]);
        assert!(pump(&mut s));
        assert!(!framed(&s, 10) && framed(&s, 20));
        c.req(21, "release", vec![], &[]);
        assert!(pump(&mut s));
        assert!(!framed(&s, 20) && !s.asked_frame.contains_key(&20));
    }

    /// A menu closed under the pointer: its surface is gone, so no leave names it, and its id used
    /// again is entered anew.
    #[test]
    fn no_leave_for_a_surface_that_is_gone() {
        let (mut c, mut s) = pair();
        c.req(1, "get_registry", vec![Arg::NewId(2)], &[]);
        let num = |name: &str| GLOBALS.iter().find(|g| g.1 == name).unwrap().0;
        c.req(2, "bind", vec![Arg::Uint(num("wl_compositor")), Arg::String(Some("wl_compositor".into())), Arg::Uint(4), Arg::NewId(4)], &[]);
        c.req(2, "bind", vec![Arg::Uint(num("wl_seat")), Arg::String(Some("wl_seat".into())), Arg::Uint(5), Arg::NewId(5)], &[]);
        c.req(5, "get_pointer", vec![Arg::NewId(6)], &[]);
        c.req(5, "get_keyboard", vec![Arg::NewId(7)], &[]);
        c.req(4, "create_surface", vec![Arg::NewId(8)], &[]);
        assert!(pump(&mut s));
        let said = |c: &mut Peer, name: &str| c.events().iter().filter(|e| e.1 == name).count();
        c.events();
        // still there: entered and left as always
        s.pointer_enter(8, 1.0, 1.0).unwrap();
        s.keyboard_enter(8).unwrap();
        assert!(s.pointer_is_on(8));
        s.pointer_leave(8).unwrap();
        s.keyboard_leave(8).unwrap();
        assert_eq!(said(&mut c, "leave"), 2);
        // destroyed while the pointer and the keyboard are on it
        s.pointer_enter(8, 1.0, 1.0).unwrap();
        s.keyboard_enter(8).unwrap();
        c.req(8, "destroy", vec![], &[]);
        assert!(pump(&mut s));
        assert!(!s.pointer_is_on(8));
        c.events();
        s.pointer_leave(8).unwrap();
        s.keyboard_leave(8).unwrap();
        s.pointer_enter(8, 1.0, 1.0).unwrap();
        assert!(c.events().is_empty(), "nothing names a surface that is gone");
        // the id used again
        c.req(4, "create_surface", vec![Arg::NewId(8)], &[]);
        assert!(pump(&mut s));
        assert!(!s.pointer_is_on(8));
        s.pointer_leave(8).unwrap();
        assert_eq!(said(&mut c, "leave"), 0);
    }

    /// A whole program's first window, as a toolkit makes it (wayland.xml, xdg-shell.xml): the
    /// registry, binding, a shared-memory buffer, an xdg toplevel with a Thai title, the initial
    /// commit and its configure, ack, attach, a frame callback; then what the compositor keeps.
    #[test]
    fn a_program_s_first_window() {
        let (mut c, mut s) = pair();
        c.req(1, "get_registry", vec![Arg::NewId(2)], &[]);
        c.req(1, "sync", vec![Arg::NewId(3)], &[]);
        assert!(pump(&mut s));
        let ev = c.events();
        let globals: Vec<String> = ev.iter().filter(|e| e.1 == "global").filter_map(|e| match &e.2[1] { Arg::String(Some(i)) => Some(i.clone()), _ => None }).collect();
        assert_eq!(globals.len(), GLOBALS.len());
        for g in ["wl_compositor", "wl_shm", "xdg_wm_base", "wl_seat", "wl_output"] {
            assert!(globals.iter().any(|x| x == g), "{g}");
        }
        assert!(ev.iter().any(|e| e.0 == 3 && e.1 == "done"), "sync answered");
        assert!(ev.iter().any(|e| e.1 == "delete_id" && e.2 == vec![Arg::Uint(3)]), "and its id given back");
        let num = |name: &str| GLOBALS.iter().find(|g| g.1 == name).unwrap().0;
        c.req(2, "bind", vec![Arg::Uint(num("wl_compositor")), Arg::String(Some("wl_compositor".into())), Arg::Uint(4), Arg::NewId(4)], &[]);
        c.req(2, "bind", vec![Arg::Uint(num("wl_shm")), Arg::String(Some("wl_shm".into())), Arg::Uint(1), Arg::NewId(5)], &[]);
        c.req(2, "bind", vec![Arg::Uint(num("xdg_wm_base")), Arg::String(Some("xdg_wm_base".into())), Arg::Uint(2), Arg::NewId(6)], &[]);
        c.req(4, "create_surface", vec![Arg::NewId(7)], &[]);
        assert!(pump(&mut s));
        let ev = c.events();
        assert!(ev.iter().any(|e| e.0 == 5 && e.1 == "format" && e.2 == vec![Arg::Uint(wl_shm::format::ARGB8888)]));
        assert!(s.error.is_none());
        // a 4 x 2 picture, ARGB8888, its first pixel green
        let mut px = vec![0u8; 32];
        px[..4].copy_from_slice(&0xFF00_8040u32.to_le_bytes());
        let fd = memory_file("t", &px).unwrap();
        c.req(5, "create_pool", vec![Arg::NewId(8), Arg::Fd, Arg::Int(32)], &[fd]);
        socket::close_fd(fd);
        c.req(8, "create_buffer", vec![Arg::NewId(9), Arg::Int(0), Arg::Int(4), Arg::Int(2), Arg::Int(16), Arg::Uint(wl_shm::format::ARGB8888)], &[]);
        c.req(6, "get_xdg_surface", vec![Arg::NewId(10), Arg::Object(7)], &[]);
        c.req(10, "get_toplevel", vec![Arg::NewId(11)], &[]);
        c.req(11, "set_title", vec![Arg::String(Some("ไฟล์ไผ่ · Phai Files".into()))], &[]);
        c.req(11, "set_app_id", vec![Arg::String(Some("phai-files".into()))], &[]);
        c.req(7, "commit", vec![], &[]);
        assert!(pump(&mut s));
        assert!(s.error.is_none(), "{:?}", s.error);
        let ev = c.events();
        assert!(ev.iter().any(|e| e.0 == 11 && e.1 == "configure"), "the toplevel configured: {ev:?}");
        let serial = ev.iter().find(|e| e.0 == 10 && e.1 == "configure").map(|e| e.2[0].clone()).expect("xdg_surface.configure");
        c.req(10, "ack_configure", vec![serial], &[]);
        c.req(7, "attach", vec![Arg::Object(9), Arg::Int(0), Arg::Int(0)], &[]);
        c.req(7, "damage", vec![Arg::Int(0), Arg::Int(0), Arg::Int(4), Arg::Int(2)], &[]);
        c.req(7, "frame", vec![Arg::NewId(12)], &[]);
        c.req(7, "commit", vec![], &[]);
        assert!(pump(&mut s));
        assert!(s.error.is_none(), "{:?}", s.error);
        assert_eq!(s.windows.len(), 1);
        assert_eq!((s.windows[0].title.as_str(), s.windows[0].app_id.as_str(), s.windows[0].surface), ("ไฟล์ไผ่ · Phai Files", "phai-files", 7));
        let p = &s.pictures[&7];
        assert_eq!((p.w, p.h, p.px[0], p.px[1]), (4, 2, 0xFF00_8040, 0));
        assert!(s.committed.contains(&7) && s.wants_frame());
        s.frame_done().unwrap();
        let ev = c.events();
        assert!(ev.iter().any(|e| e.0 == 12 && e.1 == "done"), "the frame callback: {ev:?}");
        assert!(ev.iter().any(|e| e.1 == "delete_id" && e.2 == vec![Arg::Uint(12)]));
        // the window closed by the program: the compositor lets it go
        c.req(11, "destroy", vec![], &[]);
        assert!(pump(&mut s));
        assert!(s.windows.is_empty() && s.error.is_none());
        // a request racing its object's end (the surface's damage after the toplevel went) is fine;
        // the program leaving is seen
        c.req(10, "destroy", vec![], &[]);
        c.req(10, "ack_configure", vec![Arg::Uint(1)], &[]);
        assert!(pump(&mut s) && s.error.is_none(), "{:?}", s.error);
        drop(c);
        assert!(!pump(&mut s));
    }

    /// What wayland.xml calls protocol errors are told to the program (wl_display.error) and end it.
    #[test]
    fn protocol_errors_are_said() {
        let said = |c: &mut Peer| c.events().into_iter().find(|e| e.1 == "error").map(|e| e.2[1].clone());
        // an object never made
        let (mut c, mut s) = pair();
        c.req(1, "get_registry", vec![Arg::NewId(2)], &[]);
        assert!(pump(&mut s));
        c.names.insert(40, "wl_surface");
        c.req(40, "commit", vec![], &[]);
        assert!(!pump(&mut s));
        assert_eq!(said(&mut c), Some(Arg::Uint(wl_display::error::INVALID_OBJECT)));
        // a new object on an id in use, or in the compositor's range
        for id in [2, 0xff00_0001] {
            let (mut c, mut s) = pair();
            c.req(1, "get_registry", vec![Arg::NewId(2)], &[]);
            c.req(1, "sync", vec![Arg::NewId(id)], &[]);
            c.names.insert(2, "wl_registry");
            assert!(!pump(&mut s), "{id}");
            assert_eq!(said(&mut c), Some(Arg::Uint(wl_display::error::INVALID_OBJECT)), "{id}");
        }
        // a request the interface does not have
        let (mut c, mut s) = pair();
        let mut out = vec![];
        encode(&Message { object: 1, opcode: 9, args: vec![] }, &[], &mut out).unwrap();
        socket::send(&c.s, &out, &[]).unwrap();
        assert!(!pump(&mut s));
        assert_eq!(said(&mut c), Some(Arg::Uint(wl_display::error::INVALID_METHOD)));
        // bytes that are not the request: a string with no end
        let (mut c, mut s) = pair();
        c.req(1, "get_registry", vec![Arg::NewId(2)], &[]);
        assert!(pump(&mut s));
        let _ = c.events();
        let mut bad = vec![];
        bad.extend(2u32.to_ne_bytes());
        bad.extend(((20u32) << 16).to_ne_bytes()); // bind (opcode 0), 20 bytes
        bad.extend(1u32.to_ne_bytes());
        bad.extend(8u32.to_ne_bytes()); // a string said to be 8 bytes, which is not there
        socket::send(&c.s, &bad[..16], &[]).unwrap();
        socket::send(&c.s, &[b'a', b'b', b'c', b'd'], &[]).unwrap();
        pump(&mut s);
        assert!(s.error.is_some(), "told");
        // bind above the version offered
        let (mut c, mut s) = pair();
        c.req(1, "get_registry", vec![Arg::NewId(2)], &[]);
        let n = GLOBALS.iter().find(|g| g.1 == "wl_compositor").unwrap();
        c.req(2, "bind", vec![Arg::Uint(n.0), Arg::String(Some("wl_compositor".into())), Arg::Uint(n.2 + 1), Arg::NewId(3)], &[]);
        assert!(!pump(&mut s));
        assert!(said(&mut c).is_some());
        // a descriptor promised and not sent
        let (mut c, mut s) = pair();
        c.req(1, "get_registry", vec![Arg::NewId(2)], &[]);
        let shm = GLOBALS.iter().find(|g| g.1 == "wl_shm").unwrap();
        c.req(2, "bind", vec![Arg::Uint(shm.0), Arg::String(Some("wl_shm".into())), Arg::Uint(1), Arg::NewId(3)], &[]);
        c.req(3, "create_pool", vec![Arg::NewId(4), Arg::Fd, Arg::Int(32)], &[]);
        assert!(!pump(&mut s));
        assert_eq!(said(&mut c), Some(Arg::Uint(wl_display::error::INVALID_METHOD)));
    }

    #[test]
    fn input_regions() {
        assert!(!takes_input(Some(&vec![]), 5, 5), "an empty region takes nothing");
        assert!(takes_input(None, 5, 5), "no region: everywhere");
        let r = vec![(true, 0, 0, 100, 50), (false, 10, 10, 20, 20)];
        assert!(takes_input(Some(&r), 5, 5) && !takes_input(Some(&r), 15, 15) && !takes_input(Some(&r), 5, 60));
    }
}

#[cfg(test)]
mod units_tests {
    use super::{read_pixels, Picture};

    /// A surface's size in units: its buffer over its scale (2x at 200 %), or a viewport's
    /// destination (a 1.5x buffer at 150 %, wp_fractional_scale_v1), kept with all its pixels.
    /// A see-through program (phai-app's clear ground, ARGB) is known as one, so the display frosts
    /// behind it; an XRGB one never is, whatever its top byte holds; an opaque ARGB one is not.
    #[test]
    fn see_through_pictures() {
        let bytes = |v: &[u32]| v.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<u8>>();
        let (px, lit, clear) = read_pixels(&bytes(&[0x0000_0000, 0x80_40_40_40, 0xFF_10_20_30, 0xFF00_0000]), 2, 2, 8, false);
        assert_eq!((px, lit, clear), (vec![0, 0x80_40_40_40, 0xFF_10_20_30, 0xFF00_0000], 2, true));
        let (px, _, clear) = read_pixels(&bytes(&[0x0010_2030, 0x0000_0000]), 2, 1, 8, true);
        assert_eq!((px, clear), (vec![0xFF_10_20_30, 0xFF00_0000], false), "XRGB: opaque");
        assert!(!read_pixels(&bytes(&[0xFF_10_20_30; 4]), 2, 2, 8, false).2, "ARGB all opaque");
        // a stride wider than the row, and bytes that end early
        let (px, _, _) = read_pixels(&bytes(&[0xFF00_0001, 0xDEAD_BEEF, 0xFF00_0002]), 1, 3, 8, false);
        assert_eq!(px, vec![0xFF00_0001, 0xFF00_0002], "the third row is not there");
    }

    #[test]
    fn a_picture_in_units() {
        let p = |w, h, scale, dest| Picture { w, h, px: vec![0; w * h], scale, dest, see_through: false };
        assert_eq!(p(800, 600, 1, None).units(), (800, 600));
        assert_eq!(p(1600, 1200, 2, None).units(), (800, 600));
        assert_eq!(p(1200, 900, 1, Some((800, 600))).units(), (800, 600));
    }
}
