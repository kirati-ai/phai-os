//! The server's state, its clients and their bytes: connecting, requests taken in turn, replies,
//! events and errors written, resources found and freed. Nothing here touches a socket or the
//! clock: whoever holds a [`Server`] gives it bytes ([`Server::feed`]), the time and input, lets it
//! work ([`Server::run`]) and takes what it wrote ([`Server::out`]).
//!
//! Every byte from a client is distrusted: a length is checked before a field is read, an id before
//! it is used, a size before memory is taken. What one client may hold is limited ([`MOST_MEMORY`],
//! [`MOST_RESOURCES`]); one that stops reading is not worked for ([`OUT_WAIT`]) and then cut off ([`OUT_MOST`]).

use crate::draw::{Buf, Charge};
use crate::region::{Rect, Region};
use crate::wire::*;
use crate::{cursor, damage, font, gc, input, randr, render, shm, sync, window, xi2, xkb};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::rc::Rc;

pub const ROOT: u32 = 0x40;
pub const DEFAULT_CMAP: u32 = 0x41;
pub const VIS24: u32 = 0x42;
pub const VIS32: u32 = 0x43;
/// A client's ids: its number shifted this far, then the client's own part.
pub const ID_SHIFT: u32 = 21;
pub const ID_MASK: u32 = (1 << ID_SHIFT) - 1;
pub const MOST_CLIENTS: usize = 128;
pub const MOST_RESOURCES: usize = 100_000;
/// Pictures, properties and glyphs of one client together.
pub const MOST_MEMORY: u64 = 768 << 20;
/// One picture.
pub const MOST_PICTURE: u64 = 256 << 20;
pub const MOST_ATOMS: usize = 65_536;
/// The longest request, in 4-byte units: what the setup says, and with BIG-REQUESTS.
pub const MOST_REQUEST: usize = 65_535;
pub const MOST_BIG: usize = 4 << 20;
/// Bytes waiting for a client: past the first its requests wait, past the second it is cut off when
/// more comes (one answer alone may be larger: a picture read back).
pub const OUT_WAIT: usize = 1 << 20;
pub const OUT_MOST: usize = 64 << 20;
/// Descriptors a client sent that no request has taken yet.
const MOST_FDS: usize = 16;

pub type Pix = Rc<RefCell<Buf>>;

/// What an id names, besides a window.
pub enum Res {
    Pixmap(Pix),
    Gc(Box<gc::Gc>),
    Font(Rc<font::XFont>),
    Cursor(Rc<cursor::Cursor>),
    Colormap,
    Picture(Box<render::Picture>),
    Glyphs(Rc<RefCell<render::GlyphSet>>),
    Region(Region),
    Damage(damage::Damage),
    Counter(i64),
    Alarm(sync::Alarm),
    Fence(bool),
    Seg(Rc<shm::Seg>),
}

pub struct Client {
    pub base: u32,
    inbuf: Vec<u8>,
    out: Vec<u8>,
    /// How much of `out` is written already.
    sent: usize,
    ready: bool,
    pub big: bool,
    pub seq: u16,
    pub mem: Rc<Cell<u64>>,
    pub count: usize,
    pub fds: VecDeque<File>,
    pub save: Vec<u32>,
    /// Why it is being cut off.
    pub dead: Option<String>,
    pub xkb: xkb::PerClient,
    pub xi: (u16, u16),
    pub cursor_notify: Vec<(u32, u32)>,
    /// What it asked to wait for (SYNC).
    pub wait: Option<sync::Wait>,
    /// Descriptors for it, each to go with the byte this far on in what waits to be written.
    out_fds: VecDeque<(usize, File)>,
}

pub struct Selection {
    pub window: u32,
    pub client: usize,
    pub time: u32,
}

/// A client's wish to hear of a selection's owner (XFIXES).
pub struct SelWatch {
    pub client: usize,
    pub window: u32,
    pub selection: u32,
    pub mask: u32,
}

pub struct Server {
    pub clients: Vec<Option<Client>>,
    pub w: i32,
    pub h: i32,
    pub mm: (i32, i32),
    /// The server's clock, in milliseconds; never 0 (0 is CurrentTime).
    pub now: u32,
    pub res: HashMap<u32, Res>,
    pub windows: HashMap<u32, window::Window>,
    pub atoms: HashMap<Vec<u8>, u32>,
    pub atom_names: Vec<Vec<u8>>,
    pub selections: HashMap<u32, Selection>,
    pub sel_watch: Vec<SelWatch>,
    pub grabbed_by: Option<usize>,
    pub input: input::Input,
    pub xkb: xkb::Xkb,
    pub xi: xi2::Xi,
    pub randr: randr::Randr,
    pub fonts: font::Fonts,
    pub sysv: Option<Box<dyn shm::SysV>>,
    /// The windows on top, by id: what is shown of each, for whoever shows them.
    pub tops: BTreeMap<u32, window::Top>,
    pub tree_changed: bool,
    /// The ids of every damage and every alarm there is.
    pub damages: Vec<u32>,
    pub alarms: Vec<u32>,
    pub blank: Pix,
    pub bells: u32,
    /// Every error told to a program is told on this one's log too (for finding what a program asks).
    pub tell: bool,
    turn: usize,
}

impl Server {
    pub fn new(w: i32, h: i32, mm: (i32, i32)) -> Server {
        let mut s = Server {
            clients: (0..=MOST_CLIENTS).map(|_| None).collect(),
            w: w.clamp(1, 32767),
            h: h.clamp(1, 32767),
            mm,
            now: 1,
            res: HashMap::new(),
            windows: HashMap::new(),
            atoms: HashMap::new(),
            atom_names: vec![vec![]],
            selections: HashMap::new(),
            sel_watch: vec![],
            grabbed_by: None,
            input: input::Input::default(),
            xkb: xkb::Xkb::default(),
            xi: xi2::Xi::default(),
            randr: randr::Randr::default(),
            fonts: font::Fonts::default(),
            sysv: None,
            tops: BTreeMap::new(),
            tree_changed: false,
            damages: vec![],
            alarms: vec![],
            blank: Rc::new(RefCell::new(Buf::new(0, 0, 24))),
            bells: 0,
            tell: false,
            turn: 0,
        };
        for n in crate::core::PREDEFINED {
            s.atom(n.as_bytes());
        }
        s.windows.insert(ROOT, window::Window::root(s.w, s.h));
        s.res.insert(DEFAULT_CMAP, Res::Colormap);
        s.xkb_start();
        s.xi_start();
        s
    }

    pub fn atom(&mut self, name: &[u8]) -> u32 {
        if let Some(a) = self.atoms.get(name) {
            return *a;
        }
        if self.atom_names.len() >= MOST_ATOMS {
            return 0;
        }
        let a = self.atom_names.len() as u32;
        self.atom_names.push(name.to_vec());
        self.atoms.insert(name.to_vec(), a);
        a
    }

    pub fn need_atom(&self, a: u32) -> R<u32> {
        if a == 0 || a as usize >= self.atom_names.len() {
            return bad(ATOM, a);
        }
        Ok(a)
    }

    // ------------------------------------------------------------------ clients

    /// A program connected; None when no more may. Its number, for the calls below.
    pub fn connect(&mut self) -> Option<usize> {
        let k = (1..self.clients.len()).find(|k| self.clients[*k].is_none())?;
        self.clients[k] = Some(Client {
            base: (k as u32) << ID_SHIFT,
            inbuf: vec![],
            out: vec![],
            sent: 0,
            ready: false,
            big: false,
            seq: 0,
            mem: Rc::default(),
            count: 0,
            fds: VecDeque::new(),
            save: vec![],
            dead: None,
            xkb: Default::default(),
            xi: (2, 0),
            cursor_notify: vec![],
            wait: None,
            out_fds: VecDeque::new(),
        });
        Some(k)
    }

    pub fn client(&mut self, c: usize) -> Option<&mut Client> {
        self.clients.get_mut(c)?.as_mut()
    }

    /// Whether more of its bytes should be read now: not while a whole request waits, nor while it
    /// does not read what was written for it.
    pub fn wants(&self, c: usize) -> bool {
        self.clients.get(c).and_then(|c| c.as_ref()).is_some_and(|c| c.dead.is_none() && !c.whole() && c.waits() < OUT_WAIT)
    }

    /// Whether a whole request of any client waits that could be worked on now.
    pub fn busy(&self) -> bool {
        self.clients.iter().enumerate().any(|(k, c)| c.as_ref().is_some_and(|c| c.dead.is_none() && c.whole() && c.waits() < OUT_WAIT && self.grabbed_by.is_none_or(|g| g == k)) && !self.resting(k))
    }

    /// Bytes a client sent, with the descriptors beside them.
    pub fn feed(&mut self, c: usize, b: &[u8], fds: Vec<File>) {
        if let Some(c) = self.client(c) {
            c.inbuf.extend_from_slice(b);
            c.fds.extend(fds);
            if c.fds.len() > MOST_FDS {
                c.dead = Some("descriptors sent that no request takes".into());
            }
        }
    }

    /// What waits to be written to a client: take what was written with [`Server::wrote`].
    pub fn out(&self, c: usize) -> &[u8] {
        self.clients.get(c).and_then(|c| c.as_ref()).map_or(&[], |c| &c.out[c.sent..])
    }

    pub fn wrote(&mut self, c: usize, n: usize) {
        if let Some(c) = self.client(c) {
            let n = n.min(c.waits());
            c.sent += n;
            // what is written goes when nothing waits, or when it is the larger half: so a large
            // answer taken a little at a time is not moved each time
            if c.sent > 64 << 10 && c.sent * 2 > c.out.len() || c.waits() == 0 {
                c.out.drain(..c.sent);
                c.sent = 0;
            }
            for f in &mut c.out_fds {
                f.0 = f.0.saturating_sub(n);
            }
            if c.out.is_empty() && c.out.capacity() > 1 << 20 {
                c.out = vec![];
            }
        }
    }

    /// Where in [`Server::out`] the next descriptor for a client goes: bytes before it are written
    /// first; at 0 it is taken with [`Server::out_fd`] and sent beside the next byte.
    pub fn fd_at(&self, c: usize) -> Option<usize> {
        self.clients.get(c)?.as_ref()?.out_fds.front().map(|f| f.0)
    }

    pub fn out_fd(&mut self, c: usize) -> Option<File> {
        self.client(c)?.out_fds.pop_front().map(|f| f.1)
    }

    /// The clients to be cut off, with why: [`Server::gone`] each.
    pub fn dead(&self) -> Vec<(usize, String)> {
        self.clients.iter().enumerate().filter_map(|(k, c)| Some((k, c.as_ref()?.dead.clone()?))).collect()
    }

    /// Requests done: each client in turn, one round. `more` is asked between requests of one
    /// client whether it may go on (the holder's clock).
    pub fn run(&mut self, mut more: impl FnMut(usize) -> bool) {
        let n = self.clients.len();
        self.turn = (self.turn + 1) % n;
        for i in 0..n {
            let k = (self.turn + i) % n;
            if self.grabbed_by.is_some_and(|g| g != k) {
                continue;
            }
            self.work(k, &mut more);
        }
        self.after();
    }

    /// What follows any change: the pointer over what is there now, alarms, the pointer's picture.
    pub fn after(&mut self) {
        if std::mem::take(&mut self.tree_changed) {
            self.pointer_again();
        }
        let serial = self.pointer_look().map_or(0, |k| k.serial);
        if serial != self.input.cursor_told {
            self.input.cursor_told = serial;
            self.cursor_told(serial);
        }
    }

    /// The time (milliseconds that go round), told before anything else is.
    pub fn time(&mut self, now: u32) {
        let was = std::mem::replace(&mut self.now, now.max(1));
        if was != self.now {
            self.sync_time(was);
        }
    }

    /// Whether a client asked to wait for something (SYNC) that is not there yet.
    fn resting(&self, k: usize) -> bool {
        self.clients[k].as_ref().and_then(|c| c.wait.as_ref()).is_some_and(|w| self.waits(w))
    }

    fn work(&mut self, k: usize, more: &mut impl FnMut(usize) -> bool) {
        if self.resting(k) {
            return;
        }
        let Some(c) = self.client(k) else { return };
        c.wait = None;
        if !c.whole() {
            return;
        }
        let buf = std::mem::take(&mut c.inbuf);
        let mut at = 0;
        loop {
            let Some(c) = self.client(k) else { return };
            if c.dead.is_some() || c.waits() >= OUT_WAIT || !more(k) {
                break;
            }
            let resting = c.wait.is_some();
            if resting || self.grabbed_by.is_some_and(|g| g != k) {
                break;
            }
            let Some(c) = self.client(k) else { return };
            let b = &buf[at..];
            if !c.ready {
                match first(b) {
                    Need::More => break,
                    Need::Bad(why) => {
                        c.dead = Some(why);
                        break;
                    }
                    Need::Whole(n) => {
                        at += n;
                        self.hello(k);
                        continue;
                    }
                }
            }
            let (head, len) = match size(b, c.big) {
                Need::More => break,
                Need::Bad(why) => {
                    c.dead = Some(why);
                    break;
                }
                Need::Whole(n) => (if b[2] == 0 && b[3] == 0 { 8 } else { 4 }, n),
            };
            c.seq = c.seq.wrapping_add(1);
            let (op, data) = (b[0], b[1]);
            if let Err(e) = self.request(k, op, data, Rd::new(&b[head..len])) {
                self.error(k, e, op, if op >= 128 { data as u16 } else { 0 });
            }
            at += len;
        }
        if let Some(c) = self.client(k) {
            if c.inbuf.is_empty() {
                c.inbuf = buf;
                c.inbuf.drain(..at);
                if c.inbuf.is_empty() && c.inbuf.capacity() > 256 << 10 {
                    c.inbuf = vec![];
                }
            }
        }
    }

    fn request(&mut self, c: usize, op: u8, data: u8, r: Rd) -> R {
        if op < 128 {
            return self.core(c, op, data, r);
        }
        self.extension(c, op, data, r)
    }

    pub fn error(&mut self, c: usize, e: XErr, major: u8, minor: u16) {
        if self.tell {
            eprintln!("phai-xserver: program {c}: request {major}.{minor}: error {} ({:#x})", e.0, e.1);
        }
        let w = Wr(vec![0, e.0, 0, 0]).u32(e.1).u16(minor).u8(major);
        self.send(c, w);
    }

    /// An event or an error (padded to 32 bytes), its sequence number put in.
    pub fn send(&mut self, c: usize, mut w: Wr) {
        let Some(c) = self.client(c).filter(|c| c.ready) else { return };
        if w.0.len() < 32 {
            w.0.resize(32, 0);
        }
        w.0[2..4].copy_from_slice(&c.seq.to_le_bytes());
        c.push(&w.0);
    }

    /// An event as it is, its second half-word not a number (KeymapNotify).
    pub fn send_raw(&mut self, c: usize, b: &[u8]) {
        if let Some(c) = self.client(c).filter(|c| c.ready) {
            c.push(b);
        }
    }

    /// A reply: `one` its second byte, `body` what comes after the length.
    pub fn reply(&mut self, c: usize, one: u8, body: Wr) {
        let Some(c) = self.client(c) else { return };
        let mut b = body.0;
        if b.len() < 24 {
            b.resize(24, 0);
        }
        b.resize(pad4(b.len()), 0);
        let head = Wr(vec![1, one]).u16(c.seq).u32((b.len() as u32 - 24) / 4);
        c.push(&head.0);
        c.push(&b);
    }

    /// A reply with a descriptor beside it.
    pub fn reply_fd(&mut self, c: usize, one: u8, body: Wr, f: File) {
        if let Some(c) = self.client(c) {
            c.out_fds.push_back((c.waits(), f));
        }
        self.reply(c, one, body);
    }

    fn hello(&mut self, k: usize) {
        let (w, h, mm) = (self.w as u16, self.h as u16, self.mm);
        let masks = self.windows.get(&ROOT).map_or(0, |r| r.all_masks());
        let Some(c) = self.client(k) else { return };
        let vendor = b"Phai Family by Monrak Net";
        let formats: [(u8, u8); 7] = [(1, 1), (4, 8), (8, 8), (15, 16), (16, 16), (24, 32), (32, 32)];
        let mut b = Wr::default()
            .u32(12_101_000)
            .u32(c.base)
            .u32(ID_MASK)
            .u32(0)
            .u16(vendor.len() as u16)
            .u16(MOST_REQUEST as u16)
            .bytes(&[1, formats.len() as u8, 0, 0, 32, 32, 8, 255, 0, 0, 0, 0])
            .bytes(vendor)
            .pad();
        for (d, bpp) in formats {
            b = b.bytes(&[d, bpp, 32, 0, 0, 0, 0, 0]);
        }
        b = b.u32(ROOT).u32(DEFAULT_CMAP).u32(0xff_ffff).u32(0).u32(masks).u16(w).u16(h).u16(mm.0 as u16).u16(mm.1 as u16).u16(1).u16(1).u32(VIS24).bytes(&[0, 0, 24, 7]);
        for (d, _) in formats {
            let v = match d {
                24 => VIS24,
                32 => VIS32,
                _ => 0,
            };
            b = b.bytes(&[d, 0]).u16((v != 0) as u16).u32(0);
            if v != 0 {
                b = b.u32(v).bytes(&[4, 8]).u16(256).u32(0xff_0000).u32(0xff00).u32(0xff).u32(0);
            }
        }
        let head = Wr(vec![1, 0]).u16(11).u16(0).u16((b.0.len() / 4) as u16);
        c.ready = true;
        c.push(&head.0);
        c.push(&b.0);
    }

    /// A client gone: its windows, resources, grabs and wishes with it; windows of others inside
    /// its own that it had promised to keep go to the root.
    pub fn gone(&mut self, k: usize) {
        let Some(c) = self.client(k) else { return };
        let save = std::mem::take(&mut c.save);
        c.ready = false;
        for w in save {
            self.rescue(k, w);
        }
        if self.grabbed_by == Some(k) {
            self.grabbed_by = None;
        }
        self.input_gone(k);
        self.sel_watch.retain(|w| w.client != k);
        let lost: Vec<u32> = self.selections.iter().filter(|(_, s)| s.client == k).map(|(a, _)| *a).collect();
        for a in lost {
            if let Some(s) = self.selections.get_mut(&a) {
                (s.window, s.client) = (0, 0);
            }
            self.selection_told(a, 2);
        }
        for w in self.windows.values_mut() {
            w.forget(k);
        }
        let mine = |id: &u32| (id >> ID_SHIFT) as usize == k;
        // the outermost first, so what is inside goes with it
        let mut tops: Vec<(u32, u32)> = self.windows.iter().filter(|(id, _)| mine(id)).map(|(id, w)| (w.deep, *id)).collect();
        tops.sort_unstable();
        for (_, w) in tops {
            if self.windows.contains_key(&w) {
                self.destroy_window(w);
            }
        }
        let ids: Vec<u32> = self.res.keys().copied().filter(mine).collect();
        for id in ids {
            self.free(id);
        }
        self.clients[k] = None;
        self.tree_changed = true;
    }

    // ------------------------------------------------------------------ resources

    pub fn owner(id: u32) -> usize {
        (id >> ID_SHIFT) as usize
    }

    /// An id a client made up for something new.
    pub fn new_id(&mut self, c: usize, id: u32) -> R<u32> {
        let taken = self.windows.contains_key(&id) || self.res.contains_key(&id);
        let Some(cl) = self.client(c) else { return bad(IDCHOICE, id) };
        if id & !ID_MASK != cl.base || taken {
            return bad(IDCHOICE, id);
        }
        if cl.count >= MOST_RESOURCES {
            return bad(ALLOC, id);
        }
        Ok(id)
    }

    /// `id` (checked by [`Server::new_id`]) names `r` from now on.
    pub fn add(&mut self, id: u32, r: Res) {
        if let Some(c) = self.client(Self::owner(id)) {
            c.count += 1;
        }
        self.res.insert(id, r);
    }

    pub fn free(&mut self, id: u32) {
        let Some(r) = self.res.remove(&id) else { return };
        if let Some(c) = self.client(Self::owner(id)) {
            c.count = c.count.saturating_sub(1);
        }
        match r {
            Res::Damage(_) => self.damages.retain(|d| *d != id),
            Res::Alarm(_) => self.alarms.retain(|a| *a != id),
            _ => {}
        }
    }

    pub fn charge(&mut self, c: usize, n: u64) -> R<Option<Charge>> {
        let Some(cl) = self.client(c) else { return Ok(None) };
        Charge::new(&cl.mem, n, MOST_MEMORY).map(Some).ok_or(XErr(ALLOC, 0))
    }

    /// A clear picture, its memory counted for client `c`.
    pub fn new_picture(&mut self, c: usize, w: i32, h: i32, depth: u8) -> R<Buf> {
        let n = w.max(0) as u64 * h.max(0) as u64 * 4;
        if n > MOST_PICTURE {
            return bad(ALLOC, 0);
        }
        let charge = self.charge(c, n)?;
        let mut b = Buf::new(w, h, depth);
        b.charge = charge;
        Ok(b)
    }

    pub fn pixmap(&self, id: u32) -> R<Pix> {
        match self.res.get(&id) {
            Some(Res::Pixmap(p)) => Ok(p.clone()),
            _ => bad(PIXMAP, id),
        }
    }

    pub fn win(&self, id: u32) -> R<&window::Window> {
        self.windows.get(&id).ok_or(XErr(WINDOW, id))
    }

    pub fn win_mut(&mut self, id: u32) -> R<&mut window::Window> {
        self.windows.get_mut(&id).ok_or(XErr(WINDOW, id))
    }

    pub fn gc(&self, id: u32) -> R<&gc::Gc> {
        match self.res.get(&id) {
            Some(Res::Gc(g)) => Ok(g),
            _ => bad(GCONTEXT, id),
        }
    }

    pub fn cursor_of(&self, id: u32) -> R<Rc<cursor::Cursor>> {
        match self.res.get(&id) {
            Some(Res::Cursor(c)) => Ok(c.clone()),
            _ => bad(CURSOR, id),
        }
    }

    // ------------------------------------------------------------------ the screen

    /// The screen another size: told to who asked (RANDR, and the root's own ConfigureNotify).
    pub fn resize_screen(&mut self, w: i32, h: i32, mm: (i32, i32)) {
        let (w, h) = (w.clamp(1, 32767), h.clamp(1, 32767));
        if (w, h, mm) == (self.w, self.h, self.mm) {
            return;
        }
        (self.w, self.h, self.mm) = (w, h, mm);
        if let Some(r) = self.windows.get_mut(&ROOT) {
            (r.w, r.h) = (w, h);
        }
        self.randr_changed();
        let e = ev(22, 0).u32(ROOT).u32(ROOT).u32(0).i16(0).i16(0).u16(w as u16).u16(h as u16).u16(0).u8(0);
        self.deliver(ROOT, window::mask::STRUCTURE_NOTIFY, &e);
        self.tree_changed = true;
    }

    pub fn screen(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }

    /// An event to every client that asked for `mask` on `win`; how many.
    pub fn deliver(&mut self, win: u32, mask: u32, e: &Wr) -> usize {
        let Some(w) = self.windows.get(&win) else { return 0 };
        let to: Vec<usize> = w.masks.iter().filter(|(_, m)| m & mask != 0).map(|(c, _)| *c).collect();
        for c in &to {
            self.send(*c, e.clone());
        }
        to.len()
    }
}

enum Need {
    More,
    Whole(usize),
    Bad(String),
}

/// The connection's first bytes: the byte order, the version, two strings of authorization (not
/// needed: who may connect is asked of the kernel).
fn first(b: &[u8]) -> Need {
    if b.is_empty() {
        return Need::More;
    }
    if b[0] != b'l' {
        return Need::Bad("the other byte order".into());
    }
    if b.len() < 12 {
        return Need::More;
    }
    let n = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
    let all = 12 + pad4(n(6)) + pad4(n(8));
    if n(2) != 11 {
        return Need::Bad(format!("version {} of the protocol", n(2)));
    }
    if n(6) > 256 || n(8) > 4096 {
        return Need::Bad("its first bytes".into());
    }
    if b.len() < all {
        Need::More
    } else {
        Need::Whole(all)
    }
}

/// A request's whole size in bytes.
fn size(b: &[u8], big: bool) -> Need {
    if b.len() < 4 {
        return Need::More;
    }
    let mut n = u16::from_le_bytes([b[2], b[3]]) as usize;
    if n == 0 {
        if !big {
            return Need::Bad("a request of no length".into());
        }
        if b.len() < 8 {
            return Need::More;
        }
        n = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
        if !(2..=MOST_BIG).contains(&n) {
            return Need::Bad(format!("a request of {n} units"));
        }
    }
    if b.len() < n * 4 {
        Need::More
    } else {
        Need::Whole(n * 4)
    }
}

impl Client {
    fn whole(&self) -> bool {
        !matches!(if self.ready { size(&self.inbuf, self.big) } else { first(&self.inbuf) }, Need::More)
    }
    /// What waits for it: how many of each kind.
    fn waiting(&self) -> BTreeMap<(u8, u8), usize> {
        let (mut m, mut at) = (BTreeMap::new(), self.sent);
        while let Some(h) = self.out.get(at..at + 32) {
            *m.entry((h[0], if h[0] == 35 { h[8] } else { h[1] })).or_insert(0) += 1;
            let more = if matches!(h[0], 1 | 35) { u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as usize * 4 } else { 0 };
            at += 32 + more;
        }
        m
    }

    /// Bytes not written yet.
    fn waits(&self) -> usize {
        self.out.len() - self.sent
    }

    fn push(&mut self, b: &[u8]) {
        if self.dead.is_some() {
            return;
        }
        // one answer may be as large as the largest picture (GetImage); what is not read already counts
        if self.waits() > OUT_MOST {
            self.dead = Some(format!("it does not read what was written for it (kind and its second byte, how many: {:?}; the last {:?})", self.waiting(), &b[..b.len().min(32)]));
            (self.out, self.sent) = (vec![], 0);
            return;
        }
        self.out.extend_from_slice(b);
    }
}
