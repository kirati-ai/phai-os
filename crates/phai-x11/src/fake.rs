//! A fake X server for the tests: an in-memory stream that answers the requests the window
//! manager sends (InternAtom, GetProperty, QueryTree, GetWindowAttributes, GetGeometry,
//! GetInputFocus), keeps the properties written, logs every request, and lets a test put events
//! on the wire with the server's current sequence number.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};

/// The fake server shared between a test and the connection's stream (which must be Send):
/// `borrow_mut` as a RefCell's, a poisoned lock taken all the same (a test already failing).
#[derive(Debug, Default)]
pub struct Shared<T>(Arc<Mutex<T>>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(Arc::clone(&self.0))
    }
}

impl<T> Shared<T> {
    pub fn new(v: T) -> Self {
        Shared(Arc::new(Mutex::new(v)))
    }
    pub fn borrow_mut(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub fn borrow(&self) -> MutexGuard<'_, T> {
        self.borrow_mut()
    }
}

use crate::proto::{code, err, get16, get32, op};

pub const ROOT: u32 = 0x100;
pub const ID_BASE: u32 = 0x0040_0000;
pub const ID_MASK: u32 = 0x001f_ffff;

/// A setup reply as the protocol encodes it: vendor "Phai test", two pixmap formats, one
/// screen of 1920x1080 with one depth of one visual.
pub fn setup_reply(root: u32, max_request: u16) -> Vec<u8> {
    let vendor = b"Phai test";
    let mut b = vec![1, 0];
    b.extend_from_slice(&11u16.to_le_bytes());
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&0u16.to_le_bytes()); // length, set below
    b.extend_from_slice(&12_101_011u32.to_le_bytes()); // release
    b.extend_from_slice(&ID_BASE.to_le_bytes());
    b.extend_from_slice(&ID_MASK.to_le_bytes());
    b.extend_from_slice(&256u32.to_le_bytes()); // motion buffer
    b.extend_from_slice(&(vendor.len() as u16).to_le_bytes());
    b.extend_from_slice(&max_request.to_le_bytes());
    b.push(1); // screens
    b.push(2); // formats
    b.extend_from_slice(&[0, 0, 32, 32, 8, 255]); // byte orders, scanline unit/pad, keycodes
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(vendor);
    b.extend(std::iter::repeat_n(0, (4 - vendor.len() % 4) % 4));
    b.extend_from_slice(&[1, 1, 32, 0, 0, 0, 0, 0]); // format depth 1
    b.extend_from_slice(&[24, 32, 32, 0, 0, 0, 0, 0]); // format depth 24
    // SCREEN
    b.extend_from_slice(&root.to_le_bytes());
    b.extend_from_slice(&0x20u32.to_le_bytes()); // colormap
    b.extend_from_slice(&0x00ff_ffffu32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // current input masks
    b.extend_from_slice(&1920u16.to_le_bytes());
    b.extend_from_slice(&1080u16.to_le_bytes());
    b.extend_from_slice(&508u16.to_le_bytes());
    b.extend_from_slice(&285u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&0x21u32.to_le_bytes()); // root visual
    b.extend_from_slice(&[0, 0, 24, 1]); // backing, save-unders, root depth, depths
    // DEPTH 24 with one VISUALTYPE
    b.extend_from_slice(&[24, 0]);
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&0x21u32.to_le_bytes());
    b.extend_from_slice(&[4, 8]); // TrueColor, bits per rgb
    b.extend_from_slice(&256u16.to_le_bytes());
    b.extend_from_slice(&0x00ff_0000u32.to_le_bytes());
    b.extend_from_slice(&0x0000_ff00u32.to_le_bytes());
    b.extend_from_slice(&0x0000_00ffu32.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    let units = ((b.len() - 8) / 4) as u16;
    b[6..8].copy_from_slice(&units.to_le_bytes());
    b
}

/// A window that exists: override-redirect, map state, geometry.
pub type FakeWin = (bool, u8, (i16, i16, u16, u16));

#[derive(Default)]
pub struct Fake {
    /// The last request's sequence number, as on the wire.
    pub seq: u16,
    /// Requests processed.
    pub total: u64,
    inbuf: Vec<u8>,
    setup_done: bool,
    pub out: VecDeque<u8>,
    atoms: HashMap<String, u32>,
    pub props: HashMap<(u32, u32), (u32, u8, Vec<u8>)>,
    pub children: Vec<u32>,
    /// Existing windows: override-redirect, map state, geometry.
    pub windows: HashMap<u32, FakeWin>,
    pub destroyed: HashSet<u32>,
    /// Logged requests (opcode, bytes) when `log` is on.
    pub log: Vec<(u8, Vec<u8>)>,
    pub log_on: bool,
    pub counts: HashMap<u8, u64>,
    pub other_wm: bool,
    pub closed: bool,
    pub max_request: u16,
    /// Events put on the wire when QueryTree is processed, before its reply.
    pub before_tree: Vec<[u8; 32]>,
    /// The server has no Composite extension (an X server that is not Xwayland).
    pub no_composite: bool,
    /// Clients the fake server says it has (XResQueryClients), the server and the window manager
    /// counted: bases 0, 1 << 21, 2 << 21...
    pub clients: u32,
    /// Windows whose children were redirected (CompositeRedirectSubwindows), with the update mode.
    pub redirected: Vec<(u32, u8)>,
}

/// The fake server's major opcode for Composite.
pub const COMPOSITE_OP: u8 = 142;
/// ... and for X-Resource.
pub const XRES_OP: u8 = 143;

#[derive(Clone)]
pub struct FakeStream(pub Shared<Fake>);

impl Fake {
    pub fn new() -> Shared<Fake> {
        Shared::new(Fake { log_on: true, max_request: 65535, ..Fake::default() })
    }

    pub fn atom(&mut self, name: &str) -> u32 {
        if let Some(&a) = self.atoms.get(name) {
            return a;
        }
        let a = 100 + self.atoms.len() as u32;
        self.atoms.insert(name.to_string(), a);
        a
    }

    pub fn set_prop(&mut self, window: u32, prop: u32, kind: u32, format: u8, value: &[u8]) {
        self.props.insert((window, prop), (kind, format, value.to_vec()));
    }

    pub fn set_prop32(&mut self, window: u32, prop: u32, kind: u32, values: &[u32]) {
        let b: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.set_prop(window, prop, kind, 32, &b);
    }

    pub fn prop32(&self, window: u32, prop: u32) -> Option<Vec<u32>> {
        self.props.get(&(window, prop)).map(|(_, _, v)| v.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect())
    }

    /// Puts an event on the wire with the current sequence number.
    pub fn event(&mut self, mut e: [u8; 32]) {
        if e[0] & 0x7f != code::KEYMAP_NOTIFY {
            e[2..4].copy_from_slice(&self.seq.to_le_bytes());
        }
        self.out.extend(e);
    }

    pub fn logged(&self, opcode: u8) -> Vec<&Vec<u8>> {
        self.log.iter().filter(|(o, _)| *o == opcode).map(|(_, b)| b).collect()
    }

    fn reply(&mut self, data1: u8, body: &[u8]) {
        // body: bytes 8.. of the reply (at least 24)
        let mut r = vec![1, data1];
        r.extend_from_slice(&self.seq.to_le_bytes());
        let mut body = body.to_vec();
        if body.len() < 24 {
            body.resize(24, 0);
        }
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
        r.extend_from_slice(&(((body.len() - 24) / 4) as u32).to_le_bytes());
        r.extend_from_slice(&body);
        self.out.extend(r);
    }

    fn error(&mut self, code_: u8, bad: u32, major: u8) {
        let mut e = [0u8; 32];
        e[1] = code_;
        e[2..4].copy_from_slice(&self.seq.to_le_bytes());
        e[4..8].copy_from_slice(&bad.to_le_bytes());
        e[10] = major;
        self.out.extend(e);
    }

    fn request(&mut self, r: &[u8]) {
        self.seq = self.seq.wrapping_add(1);
        self.total += 1;
        let opc = r[0];
        *self.counts.entry(opc).or_default() += 1;
        if self.log_on {
            self.log.push((opc, r.to_vec()));
        }
        match opc {
            op::CHANGE_WINDOW_ATTRIBUTES => {
                let (w, m) = (get32(r, 4), get32(r, 8));
                if w == ROOT && self.other_wm && m & crate::proto::cw::EVENT_MASK != 0 {
                    self.error(err::ACCESS, w, opc);
                }
            }
            op::GET_WINDOW_ATTRIBUTES => {
                let w = get32(r, 4);
                match self.windows.get(&w) {
                    Some(&(or, map_state, _)) if !self.destroyed.contains(&w) => {
                        let mut body = vec![0u8; 36];
                        body[0..4].copy_from_slice(&0x21u32.to_le_bytes());
                        body[4..6].copy_from_slice(&1u16.to_le_bytes());
                        body[18] = map_state;
                        body[19] = or as u8;
                        self.reply(0, &body);
                    }
                    _ => self.error(err::WINDOW, w, opc),
                }
            }
            op::GET_GEOMETRY => {
                let w = get32(r, 4);
                match self.windows.get(&w) {
                    Some(&(_, _, (x, y, ww, hh))) if !self.destroyed.contains(&w) => {
                        let mut body = vec![0u8; 24];
                        body[0..4].copy_from_slice(&ROOT.to_le_bytes());
                        body[4..6].copy_from_slice(&x.to_le_bytes());
                        body[6..8].copy_from_slice(&y.to_le_bytes());
                        body[8..10].copy_from_slice(&ww.to_le_bytes());
                        body[10..12].copy_from_slice(&hh.to_le_bytes());
                        self.reply(24, &body);
                    }
                    _ => self.error(err::DRAWABLE, w, opc),
                }
            }
            op::QUERY_EXTENSION => {
                let n = get16(r, 4) as usize;
                let name = String::from_utf8_lossy(&r[8..8 + n]).into_owned();
                let op = match name.as_str() {
                    crate::proto::composite::NAME if !self.no_composite => COMPOSITE_OP,
                    crate::proto::xres::NAME => XRES_OP,
                    _ => 0,
                };
                self.reply(0, &[(op != 0) as u8, op, 0, 0]);
            }
            XRES_OP if r[1] == crate::proto::xres::QUERY_CLIENTS => {
                let n = self.clients;
                let mut body = n.to_le_bytes().to_vec();
                body.resize(24, 0);
                for i in 0..n {
                    body.extend_from_slice(&(i << 21).to_le_bytes());
                    body.extend_from_slice(&0x001F_FFFFu32.to_le_bytes());
                }
                self.reply(0, &body);
            }
            COMPOSITE_OP if !self.no_composite => match r[1] {
                crate::proto::composite::QUERY_VERSION => self.reply(0, &[0, 0, 0, 0, 4, 0, 0, 0]),
                crate::proto::composite::REDIRECT_SUBWINDOWS => self.redirected.push((get32(r, 4), r[8])),
                _ => self.error(1, 0, opc),
            },
            op::QUERY_TREE => {
                for e in std::mem::take(&mut self.before_tree) {
                    self.event(e);
                }
                let mut body = vec![0u8; 24];
                body[0..4].copy_from_slice(&ROOT.to_le_bytes());
                body[8..10].copy_from_slice(&(self.children.len() as u16).to_le_bytes());
                for c in self.children.clone() {
                    body.extend_from_slice(&c.to_le_bytes());
                }
                self.reply(0, &body);
            }
            op::INTERN_ATOM => {
                let n = get16(r, 4) as usize;
                let name = String::from_utf8_lossy(&r[8..8 + n]).into_owned();
                let a = self.atom(&name);
                self.reply(0, &a.to_le_bytes());
            }
            op::CHANGE_PROPERTY => {
                let (w, p, t, f, n) = (get32(r, 4), get32(r, 8), get32(r, 12), r[16], get32(r, 20) as usize);
                let bytes = n * (f as usize / 8);
                self.props.insert((w, p), (t, f, r[24..24 + bytes].to_vec()));
            }
            op::DELETE_PROPERTY => {
                self.props.remove(&(get32(r, 4), get32(r, 8)));
            }
            op::GET_PROPERTY => {
                let (w, p, long_len) = (get32(r, 4), get32(r, 8), get32(r, 20) as usize);
                if self.destroyed.contains(&w) {
                    self.error(err::WINDOW, w, opc);
                    return;
                }
                match self.props.get(&(w, p)).cloned() {
                    Some((t, f, v)) => {
                        let take = v.len().min(long_len * 4);
                        let mut body = vec![0u8; 24];
                        body[0..4].copy_from_slice(&t.to_le_bytes());
                        body[4..8].copy_from_slice(&((v.len() - take) as u32).to_le_bytes());
                        body[8..12].copy_from_slice(&((take / (f as usize / 8)) as u32).to_le_bytes());
                        body.extend_from_slice(&v[..take]);
                        self.reply(f, &body);
                    }
                    None => self.reply(0, &[0u8; 24]),
                }
            }
            op::GET_INPUT_FOCUS => self.reply(1, &[0u8; 24]),
            op::MAP_WINDOW => {
                // As a server does for the window manager's MapWindow: MapNotify on the root.
                let w = get32(r, 4);
                if let Some(e) = self.windows.get_mut(&w) {
                    e.1 = 2;
                }
                self.event(ev_map_notify(w, false));
            }
            _ => {}
        }
    }
}

impl Read for FakeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut f = self.0.borrow_mut();
        if f.out.is_empty() {
            return if f.closed { Ok(0) } else { Err(io::ErrorKind::WouldBlock.into()) };
        }
        let n = buf.len().min(f.out.len());
        for (i, b) in f.out.drain(..n).enumerate() {
            buf[i] = b;
        }
        Ok(n)
    }
}

impl Write for FakeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut f = self.0.borrow_mut();
        if f.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        f.inbuf.extend_from_slice(buf);
        if !f.setup_done {
            if f.inbuf.len() < 12 {
                return Ok(buf.len());
            }
            f.inbuf.drain(..12);
            f.setup_done = true;
            let reply = setup_reply(ROOT, f.max_request);
            f.out.extend(reply);
        }
        let mut at = 0;
        loop {
            let rest = f.inbuf.len() - at;
            if rest < 4 {
                break;
            }
            let len = get16(&f.inbuf, at + 2) as usize * 4;
            assert!(len >= 4, "a request of length 0");
            if rest < len {
                break;
            }
            let r = f.inbuf[at..at + len].to_vec();
            f.request(&r);
            at += len;
        }
        f.inbuf.drain(..at);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// ----- events as the server encodes them -----

fn ev(code_: u8) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0] = code_;
    e
}
fn put32(e: &mut [u8; 32], at: usize, v: u32) {
    e[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put16(e: &mut [u8; 32], at: usize, v: u16) {
    e[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

pub fn ev_create_notify(window: u32, x: i16, y: i16, w: u16, h: u16, or: bool) -> [u8; 32] {
    let mut e = ev(code::CREATE_NOTIFY);
    put32(&mut e, 4, ROOT);
    put32(&mut e, 8, window);
    put16(&mut e, 12, x as u16);
    put16(&mut e, 14, y as u16);
    put16(&mut e, 16, w);
    put16(&mut e, 18, h);
    e[22] = or as u8;
    e
}
pub fn ev_destroy_notify(window: u32) -> [u8; 32] {
    let mut e = ev(code::DESTROY_NOTIFY);
    put32(&mut e, 4, ROOT);
    put32(&mut e, 8, window);
    e
}
pub fn ev_unmap_notify(window: u32) -> [u8; 32] {
    let mut e = ev(code::UNMAP_NOTIFY);
    put32(&mut e, 4, ROOT);
    put32(&mut e, 8, window);
    e
}
pub fn ev_map_notify(window: u32, or: bool) -> [u8; 32] {
    let mut e = ev(code::MAP_NOTIFY);
    put32(&mut e, 4, ROOT);
    put32(&mut e, 8, window);
    e[12] = or as u8;
    e
}
pub fn ev_map_request(window: u32) -> [u8; 32] {
    let mut e = ev(code::MAP_REQUEST);
    put32(&mut e, 4, ROOT);
    put32(&mut e, 8, window);
    e
}
pub fn ev_configure_notify(window: u32, x: i16, y: i16, w: u16, h: u16, or: bool) -> [u8; 32] {
    let mut e = ev(code::CONFIGURE_NOTIFY);
    put32(&mut e, 4, ROOT);
    put32(&mut e, 8, window);
    put16(&mut e, 16, x as u16);
    put16(&mut e, 18, y as u16);
    put16(&mut e, 20, w);
    put16(&mut e, 22, h);
    e[26] = or as u8;
    e
}
#[allow(clippy::too_many_arguments)]
pub fn ev_configure_request(window: u32, x: i16, y: i16, w: u16, h: u16, mask: u16) -> [u8; 32] {
    let mut e = ev(code::CONFIGURE_REQUEST);
    put32(&mut e, 4, ROOT);
    put32(&mut e, 8, window);
    put16(&mut e, 16, x as u16);
    put16(&mut e, 18, y as u16);
    put16(&mut e, 20, w);
    put16(&mut e, 22, h);
    put16(&mut e, 26, mask);
    e
}
pub fn ev_property_notify(window: u32, atom: u32) -> [u8; 32] {
    let mut e = ev(code::PROPERTY_NOTIFY);
    put32(&mut e, 4, window);
    put32(&mut e, 8, atom);
    put32(&mut e, 12, 12345);
    e
}
pub fn ev_client_message(window: u32, kind: u32, data: [u32; 5]) -> [u8; 32] {
    crate::proto::client_message(window, kind, data)
}
