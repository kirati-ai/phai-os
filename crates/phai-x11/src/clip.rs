//! Copy and paste between X11 programs (under Xwayland) and Wayland programs: the X side.
//!
//! Written from the X Window System Protocol (SetSelectionOwner, ConvertSelection,
//! SelectionRequest/SelectionClear/SelectionNotify, GetProperty with delete), the ICCCM's
//! section 2 (the TARGETS and TIMESTAMP targets, INCR for large data with its property-delete
//! handshake) and the XFIXES extension's SelectionNotify (to learn, without polling, when an X
//! client takes CLIPBOARD or PRIMARY). No other program's code.
//!
//! **Wayland to X.** [`Clip::offer`] makes Clip's own window own the selection; when an X client
//! asks for a target, Clip answers TARGETS and TIMESTAMP itself and for data emits
//! [`ClipEvent::Wanted`]; the compositor reads the bytes from the Wayland source and gives them
//! back with [`Clip::answer`] (or [`Clip::refuse`]). Data larger than one request is sent INCR.
//!
//! **X to Wayland.** When an X client takes a selection, Clip reads its TARGETS and emits
//! [`ClipEvent::XOwns`] with MIME types; [`Clip::fetch`] converts one into a property of Clip's
//! window, reads it (INCR too) and emits [`ClipEvent::Data`] or [`ClipEvent::Failed`].
//!
//! **Asynchronous and bounded.** Nothing waits for the server: [`Clip::new`] sends its
//! InternAtoms and QueryExtension and is ready when their replies have come through
//! [`Clip::handle`] (an offer or fetch made before that waits for it). At most [`MAX_REQUESTS`]
//! X requests wait or are being sent, holding at most [`MAX_SENDING`] bytes; at most
//! [`MAX_FETCHES`] fetches wait or run (one conversion at a time per selection), each at most
//! [`MAX_FETCH`] bytes. A transfer that makes no step for [`STEP`] (or an answer the compositor
//! does not give in [`ANSWER_WAIT`]) is ended by [`Clip::tick`], which the compositor calls
//! when [`Clip::next_deadline`] comes.
//!
//! **Sequence numbers keep the order.** An event about a selection that was generated before
//! Clip's latest SetSelectionOwner (its sequence number is lower) is stale and dropped, so an X
//! client that took the selection a moment before our offer does not make us think we lost it.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::conn::{Conn, Error, Event};
use crate::proto::{self, atom, cw, get32, mask, Reply, XEvent};
use crate::wm::Wm;

/// X requests (waiting for the compositor's answer, or being sent INCR) at most.
pub const MAX_REQUESTS: usize = 32;
/// Bytes held for X requestors (INCR transfers under way) at most.
pub const MAX_SENDING: usize = 256 << 20;
/// The largest selection read from an X client.
pub const MAX_FETCH: usize = 64 << 20;
/// Fetches waiting or running at most.
pub const MAX_FETCHES: usize = 64;
/// MIME types of one offer kept at most, each at most [`MAX_MIME_LEN`] bytes.
pub const MAX_MIMES: usize = 256;
pub const MAX_MIME_LEN: usize = 255;
/// Targets of an X owner read at most.
pub const MAX_TARGETS: usize = 256;
/// Atom names remembered at most (atoms of MIME types and targets; cleared when full).
pub const MAX_ATOM_CACHE: usize = 4096;
/// A transfer that makes no step for this long is ended.
pub const STEP: Duration = Duration::from_secs(10);
/// How long an X client waits for the compositor's answer (the Wayland source's bytes).
pub const ANSWER_WAIT: Duration = Duration::from_secs(30);
/// How often the owners are asked when the server has no XFIXES.
pub const POLL: Duration = Duration::from_secs(1);
/// GetProperty reads this many 4-byte units at most at once (1 MiB, well under a reply's limit).
const PIECE: u32 = 1 << 18;
/// The largest INCR chunk written (the server's maximum request length makes it smaller).
const MAX_CHUNK: usize = 1 << 20;
/// Properties of Clip's window that conversions use; one rests for [`STEP`] after a transfer
/// was ended early, so a late chunk of it never lands in another transfer.
const SLOTS: usize = 4;

/// The two selections Wayland has: wl_data_device's and the primary selection's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Selection {
    Clipboard,
    Primary,
}

impl Selection {
    pub const ALL: [Selection; 2] = [Selection::Clipboard, Selection::Primary];
    fn i(self) -> usize {
        self as usize
    }
}

/// What the compositor needs to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipEvent {
    /// An X client asks for the Wayland selection's data in `mime`: read it from the Wayland
    /// source and call [`Clip::answer`] (or [`Clip::refuse`]).
    Wanted { request_id: u64, selection: Selection, mime: String },
    /// A `Wanted` request is over without an answer (its requestor went away, or it waited too
    /// long and was refused): stop reading the Wayland source for it.
    Cancelled { request_id: u64 },
    /// An X client took the selection the compositor offered.
    Lost { selection: Selection },
    /// An X client owns the selection and offers these MIME types (comes again when it takes
    /// the selection again, with new content).
    XOwns { selection: Selection, mime_types: Vec<String> },
    /// The X client's selection is gone (it cleared it, or its window or connection went away).
    XCleared { selection: Selection },
    /// A fetch's bytes.
    Data { fetch_id: u64, bytes: Vec<u8> },
    /// A fetch failed (refused, owner changed or gone, too large, timed out).
    Failed { fetch_id: u64 },
}

const CORE_NAMES: [&str; 7 + SLOTS] =
    ["CLIPBOARD", "TARGETS", "TIMESTAMP", "MULTIPLE", "INCR", "TEXT", "UTF8_STRING", "_PHAI_CLIP_0", "_PHAI_CLIP_1", "_PHAI_CLIP_2", "_PHAI_CLIP_3"];

/// Atoms with fixed numbers whose names Clip knows without asking.
const PREDEFINED: [(u32, &str); 5] = [(1, "PRIMARY"), (2, "SECONDARY"), (atom::ATOM, "ATOM"), (19, "INTEGER"), (atom::STRING, "STRING")];

#[derive(Debug, Clone, Copy, Default)]
struct Core {
    clipboard: u32,
    targets: u32,
    timestamp: u32,
    multiple: u32,
    incr: u32,
    text: u32,
    utf8: u32,
    slots: [u32; SLOTS],
}

/// What a reply answers.
#[derive(Debug)]
enum Pend {
    Boot(usize),
    BootExt,
    Intern(String),
    Name(u32),
    Owner(Selection),
    Prop(u64),
}

/// How the bytes are changed on their way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Conv {
    None,
    /// UTF-8 from Wayland to STRING (ISO Latin-1) for X.
    Latin1,
}

#[derive(Debug)]
enum ReqState {
    Waiting,
    Incr { data: Vec<u8>, at: usize },
}

/// An X client's SelectionRequest for data.
#[derive(Debug)]
struct Req {
    sel: Selection,
    requestor: u32,
    property: u32,
    target: u32,
    ty: u32,
    conv: Conv,
    time: u32,
    state: ReqState,
    /// The last request of ours that wrote the requestor's property: a delete seen before it
    /// is about an older value.
    write_seq: u64,
    deadline: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FState {
    Queued,
    Converting,
    Reading { offset: u32 },
    IncrWait,
    IncrPiece { offset: u32 },
}

/// One conversion from an X owner: a fetch of the compositor's, or Clip's own TARGETS read.
#[derive(Debug)]
struct Fetch {
    sel: Selection,
    user: bool,
    mime: String,
    target: u32,
    tried_intern: bool,
    gen: u64,
    slot: usize,
    state: FState,
    buf: Vec<u8>,
    ty: u32,
    /// The last request of ours for this fetch (ConvertSelection or GetProperty).
    seq: u64,
    deadline: Instant,
}

#[derive(Debug, Default)]
struct Sel {
    atom: u32,
    /// The compositor's offer, while Clip owns the selection (or will, once ready).
    offer: Option<Vec<String>>,
    /// The sequence number of our last SetSelectionOwner of a window (0: none).
    own_seq: u64,
    /// The server's time of our ownership, from XFIXES (0: not known).
    owned_time: u32,
    /// The X owner (another client's window), 0 when none or ours.
    x_owner: u32,
    /// Changes with every change of owner; fetches of an older one are ended.
    x_gen: u64,
    /// `XOwns` was said for the current X owner.
    x_said: bool,
    /// MIME type to target, for the current X owner.
    x_map: Vec<(String, u32)>,
    /// The owner's targets whose names are being asked.
    names_wait: Option<(u64, Vec<u32>)>,
    active: Option<u64>,
    queue: VecDeque<u64>,
    /// The owner has been learned once (the start's GetSelectionOwner answered, an XFIXES event,
    /// or our own ownership): until then a fetch waits, so the first owner learned is the one it
    /// asks, not an "owner change" that ends it (`x-try paste` right after its start on QEMU).
    known: bool,
}

#[derive(Debug, Default, Clone, Copy)]
struct Slot {
    busy: Option<u64>,
    resting_until: Option<Instant>,
}

/// The clipboard bridge's state.
pub struct Clip {
    window: u32,
    root: u32,
    chunk: usize,
    core: Core,
    boot_list: Vec<u32>,
    boot_left: usize,
    broken: bool,
    /// XFIXES' major opcode and first event.
    xfixes: Option<(u8, u8)>,
    names: HashMap<String, u32>,
    atom_names: HashMap<u32, String>,
    interning: HashSet<String>,
    naming: HashSet<u32>,
    pend: HashMap<u64, Pend>,
    /// Requests without replies that write to a requestor: an error ends that request.
    writes: BTreeMap<u64, u64>,
    sels: [Sel; 2],
    reqs: HashMap<u64, Req>,
    sending: usize,
    fetches: HashMap<u64, Fetch>,
    slots: [Slot; SLOTS],
    next_id: u64,
    time: u32,
    later: Vec<ClipEvent>,
    next_poll: Option<Instant>,
}

/// True when server time `a` is later than `b` (times wrap around after 49.7 days).
fn later_than(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

/// A Wayland MIME type that means UTF-8 text.
fn is_utf8_mime(m: &str) -> bool {
    let m: String = m.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    matches!(m.as_str(), "text/plain;charset=utf-8" | "text/plain;charset=utf8" | "utf8_string")
}

/// A MIME type of text that is UTF-8 on the Wayland side ("text/plain" is taken as UTF-8, as
/// today's locales are).
fn is_text_mime(m: &str) -> bool {
    is_utf8_mime(m) || m == "text/plain" || m == "TEXT"
}

/// UTF-8 to ISO Latin-1 (what STRING is): a character past U+00FF, or a broken sequence, is '?'.
pub fn utf8_to_latin1(b: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(b).chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
}

/// ISO Latin-1 to UTF-8.
pub fn latin1_to_utf8(b: &[u8]) -> Vec<u8> {
    b.iter().map(|&c| c as char).collect::<String>().into_bytes()
}

impl Clip {
    /// Makes Clip's window (InputOnly, a child of the window manager's check window, so the
    /// window manager never sees it as a top-level window) and starts interning its atoms and
    /// asking for XFIXES; it is ready when their replies have come through [`Clip::handle`].
    pub fn new(conn: &mut Conn, wm: &Wm) -> Result<Clip, Error> {
        Clip::with_parent(conn, wm.check_window())
    }

    /// As [`Clip::new`], with Clip's window made a child of `parent` (an InputOnly window must
    /// have an InputOnly parent or an InputOutput one; a child of the root would be seen by the
    /// window manager as a top-level window).
    pub fn with_parent(conn: &mut Conn, parent: u32) -> Result<Clip, Error> {
        let window = conn.new_id().ok_or_else(|| Error::Protocol("no resource id left".into()))?;
        conn.create_window(0, window, parent, -1, -1, 1, 1, 0, 2, 0, &[(cw::EVENT_MASK, mask::PROPERTY_CHANGE)]);
        let mut pend = HashMap::new();
        for (i, n) in CORE_NAMES.iter().enumerate() {
            pend.insert(conn.intern_atom(false, n), Pend::Boot(i));
        }
        pend.insert(conn.query_extension(proto::xfixes::NAME), Pend::BootExt);
        let max = conn.info().max_request_length as usize * 4;
        let chunk = (max.saturating_sub(24) & !3).clamp(4, MAX_CHUNK);
        let mut c = Clip {
            window,
            root: conn.root(),
            chunk,
            core: Core::default(),
            boot_list: vec![0; CORE_NAMES.len()],
            boot_left: CORE_NAMES.len() + 1,
            broken: false,
            xfixes: None,
            names: HashMap::new(),
            atom_names: HashMap::new(),
            interning: HashSet::new(),
            naming: HashSet::new(),
            pend,
            writes: BTreeMap::new(),
            sels: [Sel { atom: 0, ..Sel::default() }, Sel { atom: 1, ..Sel::default() }],
            reqs: HashMap::new(),
            sending: 0,
            fetches: HashMap::new(),
            slots: [Slot::default(); SLOTS],
            next_id: 0,
            time: 0,
            later: Vec::new(),
            next_poll: None,
        };
        c.seed();
        Ok(c)
    }

    /// Clip's window (the owner of the selections it offers, the requestor of its fetches).
    pub fn window(&self) -> u32 {
        self.window
    }

    /// True once the atoms and the XFIXES answer are in.
    pub fn ready(&self) -> bool {
        self.boot_left == 0 && !self.broken
    }

    /// True when the server has XFIXES (else the owners are asked every [`POLL`] by
    /// [`Clip::tick`]).
    pub fn has_xfixes(&self) -> bool {
        self.xfixes.is_some()
    }

    /// True while Clip owns `sel` with the compositor's offer.
    pub fn owns(&self, sel: Selection) -> bool {
        self.sels[sel.i()].offer.is_some()
    }

    /// The X client's window that owns `sel`, as last seen.
    pub fn x_owner(&self, sel: Selection) -> Option<u32> {
        Some(self.sels[sel.i()].x_owner).filter(|&w| w != 0)
    }

    /// X requests waiting for an answer or being sent.
    pub fn request_count(&self) -> usize {
        self.reqs.len()
    }

    /// Bytes held for INCR transfers to X clients.
    pub fn sending_bytes(&self) -> usize {
        self.sending
    }

    /// Fetches waiting or running (Clip's own TARGETS reads included).
    pub fn fetch_count(&self) -> usize {
        self.fetches.len()
    }

    /// Replies Clip still waits for.
    pub fn pending_count(&self) -> usize {
        self.pend.len()
    }

    /// The largest piece written in one ChangeProperty (larger data goes INCR).
    pub fn chunk(&self) -> usize {
        self.chunk
    }

    fn next(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn seed(&mut self) {
        for (a, n) in PREDEFINED {
            self.remember(n.to_string(), a);
        }
        if self.boot_left == 0 && !self.broken {
            for (i, n) in CORE_NAMES.iter().enumerate() {
                let a = self.boot_list[i];
                self.remember(n.to_string(), a);
            }
        }
    }

    fn remember(&mut self, name: String, a: u32) {
        if a == 0 {
            return;
        }
        if self.names.len() >= MAX_ATOM_CACHE || self.atom_names.len() >= MAX_ATOM_CACHE {
            self.names.clear();
            self.atom_names.clear();
            self.seed();
        }
        self.atom_names.insert(a, name.clone());
        self.names.insert(name, a);
    }

    fn intern(&mut self, conn: &mut Conn, name: &str) {
        if self.names.contains_key(name) || self.interning.contains(name) {
            return;
        }
        self.interning.insert(name.to_string());
        let s = conn.intern_atom(false, name);
        self.pend.insert(s, Pend::Intern(name.to_string()));
    }

    fn sel_of(&self, a: u32) -> Option<Selection> {
        if a == 0 {
            return None;
        }
        Selection::ALL.into_iter().find(|s| self.sels[s.i()].atom == a)
    }

    fn see_time(&mut self, t: u32) {
        if t != 0 && (self.time == 0 || later_than(t, self.time)) {
            self.time = t;
        }
    }

    // ----- the compositor's side -----

    /// The Wayland side has a new selection with these MIME types: Clip's window takes `sel`
    /// (at once, or when Clip is ready). An empty list is [`Clip::clear`].
    pub fn offer(&mut self, conn: &mut Conn, sel: Selection, mime_types: &[String]) {
        let mut seen = HashSet::new();
        let mut list = Vec::new();
        for m in mime_types {
            if m.is_empty() || m.len() > MAX_MIME_LEN || m.contains('\0') || !seen.insert(m.as_str()) {
                continue;
            }
            list.push(m.clone());
            if list.len() == MAX_MIMES {
                break;
            }
        }
        if list.is_empty() {
            self.clear(conn, sel);
            return;
        }
        // Interned before SetSelectionOwner: their replies come before any SelectionRequest
        // that the ownership brings.
        for m in &list {
            self.intern(conn, m);
        }
        let mut out = Vec::new();
        self.leave_x_owner(conn, sel, &mut out);
        let s = &mut self.sels[sel.i()];
        s.offer = Some(list);
        s.owned_time = 0;
        if self.boot_left == 0 && !self.broken {
            self.take_ownership(conn, sel);
        }
        self.later.extend(out);
    }

    fn take_ownership(&mut self, conn: &mut Conn, sel: Selection) {
        let s = &mut self.sels[sel.i()];
        s.known = true;
        s.own_seq = conn.set_selection_owner(self.window, s.atom, 0);
    }

    /// Forgets the X owner of `sel` (Clip is taking it): its fetches end.
    fn leave_x_owner(&mut self, conn: &mut Conn, sel: Selection, out: &mut Vec<ClipEvent>) {
        let s = &mut self.sels[sel.i()];
        s.x_gen += 1;
        s.x_owner = 0;
        s.x_said = false;
        s.x_map.clear();
        s.names_wait = None;
        self.fail_sel(conn, sel, out);
    }

    /// The Wayland side cleared its selection: Clip gives `sel` up if it still owns it (with
    /// the time it took it, so an X client that took it meanwhile keeps it).
    pub fn clear(&mut self, conn: &mut Conn, sel: Selection) {
        let ready = self.boot_left == 0 && !self.broken;
        let s = &mut self.sels[sel.i()];
        if s.offer.take().is_none() {
            return;
        }
        if ready {
            conn.set_selection_owner(0, s.atom, s.owned_time);
        }
        s.owned_time = 0;
    }

    /// The bytes for a `Wanted` request. Small data is written at once; data larger than one
    /// request goes INCR. False when the request is no longer there (cancelled, answered) or
    /// the data would pass [`MAX_SENDING`] (then it is refused).
    pub fn answer(&mut self, conn: &mut Conn, request_id: u64, bytes: Vec<u8>) -> bool {
        match self.reqs.get(&request_id) {
            Some(r) if matches!(r.state, ReqState::Waiting) => {}
            _ => return false,
        }
        let r = &self.reqs[&request_id];
        let (requestor, property, target, time, ty, conv, sel) = (r.requestor, r.property, r.target, r.time, r.ty, r.conv, r.sel);
        let data = match conv {
            Conv::Latin1 => utf8_to_latin1(&bytes),
            Conv::None => bytes,
        };
        let sel_atom = self.sels[sel.i()].atom;
        if data.len() <= self.chunk {
            self.reqs.remove(&request_id);
            conn.change_property(requestor, property, ty, 8, &data);
            self.notify(conn, requestor, sel_atom, target, property, time);
            return true;
        }
        if self.sending + data.len() > MAX_SENDING {
            self.refuse(conn, request_id);
            return false;
        }
        let mut seqs = Vec::with_capacity(3);
        // PropertyChange on the requestor, to see it delete each piece. Replacing our client's
        // event mask there is safe: the window manager selects only PropertyChange on client
        // windows; the root (and our own windows) already have it and are left alone.
        if requestor != self.root && requestor != self.window {
            seqs.push(conn.change_window_attributes(requestor, &[(cw::EVENT_MASK, mask::PROPERTY_CHANGE)]));
        }
        let header = conn.change_property32(requestor, property, self.core.incr, &[data.len().min(u32::MAX as usize) as u32]);
        seqs.push(header);
        seqs.push(self.notify(conn, requestor, sel_atom, target, property, time));
        for s in seqs {
            self.writes.insert(s, request_id);
        }
        self.sending += data.len();
        let r = self.reqs.get_mut(&request_id).unwrap();
        r.state = ReqState::Incr { data, at: 0 };
        r.write_seq = header;
        r.deadline = Instant::now() + STEP;
        true
    }

    /// Refuses a `Wanted` request (the X client is told the conversion failed). False when it
    /// is no longer waiting.
    pub fn refuse(&mut self, conn: &mut Conn, request_id: u64) -> bool {
        match self.reqs.get(&request_id) {
            Some(r) if matches!(r.state, ReqState::Waiting) => {}
            _ => return false,
        }
        let r = self.reqs.remove(&request_id).unwrap();
        let sel_atom = self.sels[r.sel.i()].atom;
        self.notify(conn, r.requestor, sel_atom, r.target, 0, r.time);
        true
    }

    /// Asks the X owner of `sel` for its data as `mime`; the answer comes as
    /// [`ClipEvent::Data`] or [`ClipEvent::Failed`] with the id returned. Fails at once (in the
    /// next `handle` or `tick`) while Clip itself owns `sel`, or when [`MAX_FETCHES`] wait.
    pub fn fetch(&mut self, conn: &mut Conn, sel: Selection, mime: &str) -> u64 {
        let id = self.next();
        let s = &self.sels[sel.i()];
        if self.broken || s.offer.is_some() || self.fetches.len() >= MAX_FETCHES || mime.is_empty() || mime.len() > MAX_MIME_LEN {
            self.later.push(ClipEvent::Failed { fetch_id: id });
            return id;
        }
        let gen = s.x_gen;
        self.fetches.insert(
            id,
            Fetch {
                sel,
                user: true,
                mime: mime.to_string(),
                target: 0,
                tried_intern: false,
                gen,
                slot: 0,
                state: FState::Queued,
                buf: Vec::new(),
                ty: 0,
                seq: 0,
                deadline: Instant::now() + STEP,
            },
        );
        self.sels[sel.i()].queue.push_back(id);
        let mut out = Vec::new();
        self.pump(conn, sel, Instant::now(), &mut out);
        self.later.extend(out);
        id
    }

    // ----- the server's side -----

    /// One X message handled; returns what the compositor needs to know (with what an `offer`
    /// or `fetch` since the last call had to say).
    pub fn handle(&mut self, conn: &mut Conn, ev: &Event) -> Vec<ClipEvent> {
        let mut out = std::mem::take(&mut self.later);
        let now = Instant::now();
        match ev {
            Event::Reply { seq, reply } => {
                self.prune(*seq);
                if let Some(p) = self.pend.remove(seq) {
                    self.reply(conn, *seq, p, Some(reply), now, &mut out);
                }
            }
            Event::Error(e) => {
                if let Some(id) = self.writes.remove(&e.seq) {
                    self.drop_req(id, &mut out);
                }
                self.prune(e.seq);
                if let Some(p) = self.pend.remove(&e.seq) {
                    self.reply(conn, e.seq, p, None, now, &mut out);
                }
            }
            Event::X { seq, ev, .. } => {
                self.prune(*seq);
                self.event(conn, *seq, ev, now, &mut out);
            }
        }
        out
    }

    /// Requests numbered below `seq` can no longer get an error.
    fn prune(&mut self, seq: u64) {
        if self.writes.first_key_value().is_some_and(|(&k, _)| k < seq) {
            self.writes = self.writes.split_off(&seq);
        }
    }

    /// Ends what waited too long and lets rested properties be used again; call it when
    /// [`Clip::next_deadline`] comes (and now and then).
    pub fn tick(&mut self, conn: &mut Conn, now: Instant) -> Vec<ClipEvent> {
        let mut out = std::mem::take(&mut self.later);
        let late: Vec<u64> = self.reqs.iter().filter(|(_, r)| r.deadline <= now).map(|(&id, _)| id).collect();
        for id in late {
            if matches!(self.reqs.get(&id), Some(r) if matches!(r.state, ReqState::Waiting)) {
                self.refuse(conn, id);
                out.push(ClipEvent::Cancelled { request_id: id });
            } else {
                self.drop_req(id, &mut out);
            }
        }
        let late: Vec<u64> = self.fetches.iter().filter(|(_, f)| f.state != FState::Queued && f.deadline <= now).map(|(&id, _)| id).collect();
        for id in late {
            self.fail(conn, id, true, now, &mut out);
        }
        for s in self.slots.iter_mut() {
            if s.resting_until.is_some_and(|t| t <= now) {
                s.resting_until = None;
            }
        }
        for sel in Selection::ALL {
            self.pump(conn, sel, now, &mut out);
        }
        if self.ready() && self.xfixes.is_none() && self.next_poll.is_none_or(|t| t <= now) {
            for sel in Selection::ALL {
                let s = conn.get_selection_owner(self.sels[sel.i()].atom);
                self.pend.insert(s, Pend::Owner(sel));
            }
            self.next_poll = Some(now + POLL);
        }
        out
    }

    /// When [`Clip::tick`] next has something to do.
    pub fn next_deadline(&self) -> Option<Instant> {
        let reqs = self.reqs.values().map(|r| r.deadline);
        let fetches = self.fetches.values().filter(|f| f.state != FState::Queued).map(|f| f.deadline);
        let slots = self.slots.iter().filter_map(|s| s.resting_until);
        let poll = if self.ready() && self.xfixes.is_none() { self.next_poll } else { None };
        reqs.chain(fetches).chain(slots).chain(poll).min()
    }

    fn reply(&mut self, conn: &mut Conn, seq: u64, p: Pend, reply: Option<&Reply>, now: Instant, out: &mut Vec<ClipEvent>) {
        match p {
            Pend::Boot(i) => {
                if let Some(Reply::Atom(a)) = reply {
                    self.boot_list[i] = *a;
                }
                self.boot_step(conn, now, out);
            }
            Pend::BootExt => {
                if let Some(Reply::Extension { present: true, major_opcode, first_event, .. }) = reply {
                    self.xfixes = Some((*major_opcode, *first_event));
                }
                self.boot_step(conn, now, out);
            }
            Pend::Intern(name) => {
                self.interning.remove(&name);
                if let Some(Reply::Atom(a)) = reply {
                    self.remember(name, *a);
                }
                for sel in Selection::ALL {
                    self.pump(conn, sel, now, out);
                }
            }
            Pend::Name(a) => {
                self.naming.remove(&a);
                if let Some(Reply::AtomName(n)) = reply {
                    self.remember(n.clone(), a);
                }
                for sel in Selection::ALL {
                    self.try_announce(sel, out);
                }
            }
            Pend::Owner(sel) => match reply {
                Some(Reply::Owner(o)) if seq >= self.sels[sel.i()].own_seq => self.owner_seen(conn, sel, *o, false, now, out),
                // older than our own ownership, or an error: known all the same (waiting fetches go on)
                _ => {
                    self.sels[sel.i()].known = true;
                    self.pump(conn, sel, now, out);
                }
            },
            Pend::Prop(id) => self.prop_reply(conn, id, seq, reply, now, out),
        }
    }

    fn boot_step(&mut self, conn: &mut Conn, now: Instant, out: &mut Vec<ClipEvent>) {
        self.boot_left -= 1;
        if self.boot_left > 0 {
            return;
        }
        if self.boot_list.contains(&0) {
            // Without its atoms Clip can do nothing: every fetch fails, offers are dropped.
            self.broken = true;
            let ids: Vec<u64> = self.fetches.keys().copied().collect();
            for id in ids {
                if self.fetches.remove(&id).is_some_and(|f| f.user) {
                    out.push(ClipEvent::Failed { fetch_id: id });
                }
            }
            for s in self.sels.iter_mut() {
                s.queue.clear();
                s.offer = None;
            }
            return;
        }
        let l = &self.boot_list;
        let mut slots = [0; SLOTS];
        slots.copy_from_slice(&l[7..7 + SLOTS]);
        self.core = Core { clipboard: l[0], targets: l[1], timestamp: l[2], multiple: l[3], incr: l[4], text: l[5], utf8: l[6], slots };
        self.sels[Selection::Clipboard.i()].atom = self.core.clipboard;
        self.seed();
        if let Some((op, _)) = self.xfixes {
            conn.xfixes_query_version(op);
            for sel in Selection::ALL {
                let m = proto::xfixes::SET_SELECTION_OWNER | proto::xfixes::SELECTION_WINDOW_DESTROY | proto::xfixes::SELECTION_CLIENT_CLOSE;
                conn.xfixes_select_selection_input(op, self.window, self.sels[sel.i()].atom, m);
            }
        } else {
            self.next_poll = Some(now + POLL);
        }
        for sel in Selection::ALL {
            let s = conn.get_selection_owner(self.sels[sel.i()].atom);
            self.pend.insert(s, Pend::Owner(sel));
            if self.sels[sel.i()].offer.is_some() {
                self.take_ownership(conn, sel);
            }
        }
        for sel in Selection::ALL {
            self.pump(conn, sel, now, out);
        }
    }

    fn event(&mut self, conn: &mut Conn, seq: u64, ev: &XEvent, now: Instant, out: &mut Vec<ClipEvent>) {
        if !self.ready() {
            return;
        }
        match *ev {
            XEvent::SelectionRequest { time, owner, requestor, selection, target, property } if owner == self.window => {
                self.see_time(time);
                self.request(conn, time, requestor, selection, target, property, now, out);
            }
            XEvent::SelectionClear { time, owner, selection } if owner == self.window => {
                self.see_time(time);
                let Some(sel) = self.sel_of(selection) else { return };
                let s = &mut self.sels[sel.i()];
                // A clear of an ownership older than our latest SetSelectionOwner is stale.
                if s.offer.is_none() || seq < s.own_seq || (s.owned_time != 0 && time != 0 && later_than(s.owned_time, time)) {
                    return;
                }
                s.offer = None;
                s.owned_time = 0;
                out.push(ClipEvent::Lost { selection: sel });
            }
            XEvent::SelectionNotify { requestor, selection, target, property, time } if requestor == self.window => {
                self.see_time(time);
                self.notified(conn, seq, selection, target, property, now, out);
            }
            XEvent::PropertyNotify { window, atom: at, time, deleted } => {
                self.see_time(time);
                if window == self.window {
                    if !deleted {
                        self.new_value(conn, seq, at, now);
                    }
                } else if deleted {
                    self.requestor_deleted(conn, seq, window, at, now);
                }
            }
            XEvent::DestroyNotify { window, .. } => {
                let gone: Vec<u64> = self.reqs.iter().filter(|(_, r)| r.requestor == window).map(|(&id, _)| id).collect();
                for id in gone {
                    self.drop_req(id, out);
                }
            }
            XEvent::Other { code, ref raw } if self.xfixes.is_some_and(|(_, first)| first != 0 && code == first.wrapping_add(proto::xfixes::SELECTION_NOTIFY) & 0x7f) => {
                self.xfixes_event(conn, seq, raw, now, out);
            }
            _ => {}
        }
    }

    fn xfixes_event(&mut self, conn: &mut Conn, seq: u64, raw: &[u8; 32], now: Instant, out: &mut Vec<ClipEvent>) {
        if get32(raw, 4) != self.window {
            return;
        }
        // Subtypes 1 and 2: the owner's window was destroyed or its client closed; the
        // selection has no owner now.
        let owner = if raw[1] == 0 { get32(raw, 8) } else { 0 };
        let (selection, ts, sel_ts) = (get32(raw, 12), get32(raw, 16), get32(raw, 20));
        self.see_time(ts);
        let Some(sel) = self.sel_of(selection) else { return };
        let s = &mut self.sels[sel.i()];
        if seq < s.own_seq {
            return;
        }
        if owner == self.window {
            if s.offer.is_some() {
                s.owned_time = sel_ts;
            }
            return;
        }
        self.owner_seen(conn, sel, owner, true, now, out);
    }

    /// The owner of `sel` is `o` (from XFIXES, or a GetSelectionOwner reply).
    fn owner_seen(&mut self, conn: &mut Conn, sel: Selection, o: u32, from_event: bool, now: Instant, out: &mut Vec<ClipEvent>) {
        let first = !self.sels[sel.i()].known;
        self.sels[sel.i()].known = true;
        if o == self.window {
            if first {
                self.pump(conn, sel, now, out);
            }
            return;
        }
        let s = &mut self.sels[sel.i()];
        // The same client setting the selection again has new content: only a poll that sees
        // the same owner says nothing new.
        if o == s.x_owner && (o == 0 || !from_event) {
            if first {
                self.pump(conn, sel, now, out);
            }
            return;
        }
        if o == 0 && s.offer.is_some() {
            // Cleared while ours: the SelectionClear tells it, in order.
            return;
        }
        if s.offer.take().is_some() {
            s.owned_time = 0;
            out.push(ClipEvent::Lost { selection: sel });
        }
        let said = s.x_said;
        // the first owner learned: nothing was asked of an earlier one, so the fetches waiting
        // are for this one and go on; after that, a fetch not yet asked of the owner that left
        // asks the new one (the clipboard changed before it was read: what is on it now), and
        // only one already asked ends
        if !first {
            let waiting: Vec<u64> = self.fetches.iter().filter(|(_, f)| f.sel == sel && f.user && f.state == FState::Queued).map(|(&id, _)| id).collect();
            let kept: Vec<(u64, Fetch)> = waiting.into_iter().filter_map(|id| self.fetches.remove(&id).map(|f| (id, f))).collect();
            self.leave_x_owner(conn, sel, out);
            let gen = self.sels[sel.i()].x_gen;
            for (id, mut f) in kept {
                f.gen = gen;
                f.target = 0;
                f.tried_intern = false;
                self.fetches.insert(id, f);
                self.sels[sel.i()].queue.push_back(id);
            }
        }
        let s = &mut self.sels[sel.i()];
        s.x_owner = o;
        if o == 0 {
            if said {
                out.push(ClipEvent::XCleared { selection: sel });
            }
            return;
        }
        let gen = s.x_gen;
        let id = self.next();
        self.fetches.insert(
            id,
            Fetch {
                sel,
                user: false,
                mime: String::new(),
                target: self.core.targets,
                tried_intern: true,
                gen,
                slot: 0,
                state: FState::Queued,
                buf: Vec::new(),
                ty: 0,
                seq: 0,
                deadline: now + STEP,
            },
        );
        self.sels[sel.i()].queue.push_front(id);
        self.pump(conn, sel, now, out);
    }

    // ----- Wayland to X -----

    #[allow(clippy::too_many_arguments)]
    fn request(&mut self, conn: &mut Conn, time: u32, requestor: u32, selection: u32, target: u32, property: u32, now: Instant, out: &mut Vec<ClipEvent>) {
        // An obsolete client gives no property: the target names it (ICCCM 2.2).
        let property = if property == 0 { target } else { property };
        let Some(sel) = self.sel_of(selection) else {
            self.notify(conn, requestor, selection, target, 0, time);
            return;
        };
        let s = &self.sels[sel.i()];
        let refuse = s.offer.is_none()
            || requestor == self.window
            || requestor == 0
            || (time != 0 && s.owned_time != 0 && later_than(s.owned_time, time))
            || target == self.core.multiple;
        if refuse {
            self.notify(conn, requestor, selection, target, 0, time);
            return;
        }
        if target == self.core.targets {
            let list = self.targets_of(sel);
            conn.change_property32(requestor, property, atom::ATOM, &list);
            self.notify(conn, requestor, selection, target, property, time);
            return;
        }
        if target == self.core.timestamp {
            let t = if s.owned_time != 0 { s.owned_time } else { self.time };
            conn.change_property32(requestor, property, 19, &[t]);
            self.notify(conn, requestor, selection, target, property, time);
            return;
        }
        let Some((mime, ty, conv)) = self.pick(sel, target) else {
            self.notify(conn, requestor, selection, target, 0, time);
            return;
        };
        if self.reqs.len() >= MAX_REQUESTS || self.reqs.values().any(|r| r.requestor == requestor && r.property == property) {
            self.notify(conn, requestor, selection, target, 0, time);
            return;
        }
        let id = self.next();
        self.reqs.insert(id, Req { sel, requestor, property, target, ty, conv, time, state: ReqState::Waiting, write_seq: 0, deadline: now + ANSWER_WAIT });
        out.push(ClipEvent::Wanted { request_id: id, selection: sel, mime });
    }

    /// The offer's text MIME type (UTF-8 first).
    fn text_mime(offer: &[String]) -> Option<&String> {
        offer.iter().find(|m| is_utf8_mime(m)).or_else(|| offer.iter().find(|m| m.as_str() == "text/plain"))
    }

    /// TARGETS of our offer: TARGETS, TIMESTAMP, the text targets when there is text, and each
    /// MIME type's own atom.
    fn targets_of(&self, sel: Selection) -> Vec<u32> {
        let mut v = vec![self.core.targets, self.core.timestamp];
        let Some(offer) = &self.sels[sel.i()].offer else { return v };
        if Clip::text_mime(offer).is_some() {
            v.extend([self.core.utf8, self.core.text, atom::STRING]);
        }
        for m in offer {
            if let Some(&a) = self.names.get(m) {
                if !v.contains(&a) {
                    v.push(a);
                }
            }
        }
        v
    }

    /// The MIME type to read for `target`, the property type to write and the conversion.
    fn pick(&self, sel: Selection, target: u32) -> Option<(String, u32, Conv)> {
        let offer = self.sels[sel.i()].offer.as_ref()?;
        let text = Clip::text_mime(offer);
        if target == self.core.utf8 || target == self.core.text {
            return text.map(|m| (m.clone(), self.core.utf8, Conv::None));
        }
        if target == atom::STRING {
            return text.map(|m| (m.clone(), atom::STRING, Conv::Latin1));
        }
        let name = self.atom_names.get(&target)?;
        offer.iter().find(|m| *m == name).map(|m| (m.clone(), target, Conv::None))
    }

    /// SendEvent of a SelectionNotify (`property` 0: refused).
    fn notify(&self, conn: &mut Conn, requestor: u32, selection: u32, target: u32, property: u32, time: u32) -> u64 {
        conn.send_event(false, requestor, 0, &proto::selection_notify(time, requestor, selection, target, property))
    }

    /// A request ends without more writes (its requestor went away, or a write failed).
    fn drop_req(&mut self, id: u64, out: &mut Vec<ClipEvent>) {
        let Some(r) = self.reqs.remove(&id) else { return };
        match r.state {
            ReqState::Waiting => out.push(ClipEvent::Cancelled { request_id: id }),
            ReqState::Incr { data, .. } => self.sending -= data.len(),
        }
    }

    /// The requestor deleted a property: the next INCR piece goes (the last, empty, ends it).
    fn requestor_deleted(&mut self, conn: &mut Conn, seq: u64, window: u32, property: u32, now: Instant) {
        let Some((&id, _)) = self.reqs.iter().find(|(_, r)| r.requestor == window && r.property == property && matches!(r.state, ReqState::Incr { .. })) else { return };
        let chunk = self.chunk;
        let r = self.reqs.get_mut(&id).unwrap();
        if seq < r.write_seq {
            return;
        }
        let ReqState::Incr { data, at } = &mut r.state else { return };
        if *at < data.len() {
            let n = chunk.min(data.len() - *at);
            let s = conn.change_property(window, property, r.ty, 8, &data[*at..*at + n]);
            *at += n;
            r.write_seq = s;
            r.deadline = now + STEP;
            self.writes.insert(s, id);
        } else {
            conn.change_property(window, property, r.ty, 8, &[]);
            let len = data.len();
            self.reqs.remove(&id);
            self.sending -= len;
        }
    }

    // ----- X to Wayland -----

    /// The target to convert to for `mime`; `None` when its atom is not known yet.
    fn resolve(&self, sel: Selection, mime: &str) -> Option<u32> {
        if let Some((_, t)) = self.sels[sel.i()].x_map.iter().find(|(m, _)| m == mime) {
            return Some(*t);
        }
        if is_utf8_mime(mime) || mime == "TEXT" {
            return Some(self.core.utf8);
        }
        if mime == "text/plain" {
            return Some(atom::STRING);
        }
        self.names.get(mime).copied()
    }

    /// Starts the next conversion of `sel` when none runs and a property is free.
    fn pump(&mut self, conn: &mut Conn, sel: Selection, now: Instant, out: &mut Vec<ClipEvent>) {
        while self.ready() && self.sels[sel.i()].known && self.sels[sel.i()].active.is_none() {
            let Some(&id) = self.sels[sel.i()].queue.front() else { return };
            let Some(f) = self.fetches.get(&id) else {
                self.sels[sel.i()].queue.pop_front();
                continue;
            };
            if f.target == 0 {
                let (mime, tried) = (f.mime.clone(), f.tried_intern);
                match self.resolve(sel, &mime) {
                    Some(t) => self.fetches.get_mut(&id).unwrap().target = t,
                    None if self.interning.contains(&mime) => return,
                    None if tried => {
                        self.fail(conn, id, false, now, out);
                        continue;
                    }
                    None => {
                        self.fetches.get_mut(&id).unwrap().tried_intern = true;
                        self.intern(conn, &mime);
                        return;
                    }
                }
            }
            let Some(k) = self.slots.iter().position(|s| s.busy.is_none() && s.resting_until.is_none_or(|t| t <= now)) else { return };
            self.sels[sel.i()].queue.pop_front();
            self.slots[k] = Slot { busy: Some(id), resting_until: None };
            let slot_atom = self.core.slots[k];
            let sel_atom = self.sels[sel.i()].atom;
            let f = self.fetches.get_mut(&id).unwrap();
            conn.delete_property(self.window, slot_atom);
            // CurrentTime: the owner we convert from is the one that owns it when the server
            // takes the request; a change of owner ends this fetch anyway.
            f.seq = conn.convert_selection(self.window, sel_atom, f.target, slot_atom, 0);
            f.slot = k;
            f.state = FState::Converting;
            f.deadline = now + STEP;
            self.sels[sel.i()].active = Some(id);
        }
    }

    fn get_piece(&mut self, conn: &mut Conn, id: u64, offset: u32) -> u64 {
        let slot_atom = self.core.slots[self.fetches[&id].slot];
        let s = conn.get_property_delete(self.window, slot_atom, 0, offset, PIECE);
        self.pend.insert(s, Pend::Prop(id));
        s
    }

    #[allow(clippy::too_many_arguments)]
    fn notified(&mut self, conn: &mut Conn, seq: u64, selection: u32, target: u32, property: u32, now: Instant, out: &mut Vec<ClipEvent>) {
        let Some(sel) = self.sel_of(selection) else { return };
        let Some(id) = self.sels[sel.i()].active else { return };
        let Some(f) = self.fetches.get(&id) else { return };
        if f.state != FState::Converting || f.target != target || seq < f.seq {
            return;
        }
        if property == 0 {
            self.fail(conn, id, false, now, out);
            return;
        }
        if property != self.core.slots[f.slot] {
            // An answer to an older conversion, into a property no longer ours to read.
            return;
        }
        let s = self.get_piece(conn, id, 0);
        let f = self.fetches.get_mut(&id).unwrap();
        f.seq = s;
        f.state = FState::Reading { offset: 0 };
        f.deadline = now + STEP;
    }

    fn new_value(&mut self, conn: &mut Conn, seq: u64, at: u32, now: Instant) {
        let Some(k) = self.core.slots.iter().position(|&a| a == at) else { return };
        match self.slots[k].busy {
            Some(id) => {
                let Some(f) = self.fetches.get(&id) else { return };
                if f.state != FState::IncrWait || seq < f.seq {
                    return;
                }
                let s = self.get_piece(conn, id, 0);
                let f = self.fetches.get_mut(&id).unwrap();
                f.seq = s;
                f.state = FState::IncrPiece { offset: 0 };
                f.deadline = now + STEP;
            }
            None => {
                if self.slots[k].resting_until.is_some() {
                    // A late piece of a transfer that was ended: thrown away, and the
                    // property rests longer.
                    conn.delete_property(self.window, at);
                    self.slots[k].resting_until = Some(now + STEP);
                }
            }
        }
    }

    fn prop_reply(&mut self, conn: &mut Conn, id: u64, seq: u64, reply: Option<&Reply>, now: Instant, out: &mut Vec<ClipEvent>) {
        let Some(f) = self.fetches.get(&id) else { return };
        if f.seq != seq {
            return;
        }
        let Some(Reply::Property(p)) = reply else {
            self.fail(conn, id, true, now, out);
            return;
        };
        let incr_atom = self.core.incr;
        let (state, have) = (f.state, f.buf.len());
        let (offset, incr) = match state {
            FState::Reading { offset } => (offset, false),
            FState::IncrPiece { offset } => (offset, true),
            _ => return,
        };
        if !incr && offset == 0 && p.kind == incr_atom {
            if p.bytes_after != 0 {
                conn.delete_property(self.window, self.core.slots[f.slot]);
            }
            // The INCR property is a lower bound of the size (ICCCM 2.7.2).
            let lower = p.value.get(..4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
            if lower > MAX_FETCH {
                self.fail(conn, id, true, now, out);
                return;
            }
            let f = self.fetches.get_mut(&id).unwrap();
            f.state = FState::IncrWait;
            f.deadline = now + STEP;
            return;
        }
        if p.kind == 0 {
            if incr {
                // Nothing there (deleted meanwhile): wait for the next piece.
                let f = self.fetches.get_mut(&id).unwrap();
                f.state = FState::IncrWait;
            } else {
                self.fail(conn, id, false, now, out);
            }
            return;
        }
        if incr && offset == 0 && p.value.is_empty() && p.bytes_after == 0 {
            self.finish(conn, id, now, out);
            return;
        }
        let total = have as u64 + p.value.len() as u64 + u64::from(p.bytes_after);
        let broken = p.bytes_after > 0 && (p.value.is_empty() || p.value.len() % 4 != 0);
        if total > MAX_FETCH as u64 || broken {
            conn.delete_property(self.window, self.core.slots[f.slot]);
            self.fail(conn, id, true, now, out);
            return;
        }
        let more = p.bytes_after > 0;
        let next_offset = offset.saturating_add((p.value.len() / 4) as u32);
        {
            let f = self.fetches.get_mut(&id).unwrap();
            if f.ty == 0 {
                f.ty = p.kind;
            }
            f.buf.extend_from_slice(&p.value);
            f.deadline = now + STEP;
        }
        if more {
            let s = self.get_piece(conn, id, next_offset);
            let f = self.fetches.get_mut(&id).unwrap();
            f.seq = s;
            f.state = if incr { FState::IncrPiece { offset: next_offset } } else { FState::Reading { offset: next_offset } };
        } else if incr {
            self.fetches.get_mut(&id).unwrap().state = FState::IncrWait;
        } else {
            self.finish(conn, id, now, out);
        }
    }

    fn release(&mut self, f: &Fetch, id: u64, rest: bool, conn: &mut Conn, now: Instant) {
        if f.state != FState::Queued && self.slots[f.slot].busy == Some(id) {
            self.slots[f.slot].busy = None;
            if rest {
                self.slots[f.slot].resting_until = Some(now + STEP);
                conn.delete_property(self.window, self.core.slots[f.slot]);
            }
        }
        let s = &mut self.sels[f.sel.i()];
        if s.active == Some(id) {
            s.active = None;
        }
        if f.state == FState::Queued {
            s.queue.retain(|&q| q != id);
        }
    }

    fn finish(&mut self, conn: &mut Conn, id: u64, now: Instant, out: &mut Vec<ClipEvent>) {
        let Some(f) = self.fetches.remove(&id) else { return };
        self.release(&f, id, false, conn, now);
        if f.user {
            let bytes = if f.ty == atom::STRING && is_text_mime(&f.mime) { latin1_to_utf8(&f.buf) } else { f.buf };
            out.push(ClipEvent::Data { fetch_id: id, bytes });
        } else {
            self.targets_read(conn, f.sel, f.gen, &f.buf, out);
        }
        self.pump(conn, f.sel, now, out);
    }

    /// A fetch ends without data; `rest`: its property may still get late writes.
    fn fail(&mut self, conn: &mut Conn, id: u64, rest: bool, now: Instant, out: &mut Vec<ClipEvent>) {
        let Some(f) = self.fetches.remove(&id) else { return };
        self.release(&f, id, rest, conn, now);
        if f.user {
            out.push(ClipEvent::Failed { fetch_id: id });
        } else if f.gen == self.sels[f.sel.i()].x_gen {
            // No TARGETS: what nearly every X client has.
            let (u, s) = (self.core.utf8, atom::STRING);
            let sl = &mut self.sels[f.sel.i()];
            sl.x_map = vec![("text/plain;charset=utf-8".into(), u), ("UTF8_STRING".into(), u), ("text/plain".into(), s), ("STRING".into(), s)];
            sl.x_said = true;
            out.push(ClipEvent::XOwns { selection: f.sel, mime_types: sl.x_map.iter().map(|(m, _)| m.clone()).collect() });
        }
        self.pump(conn, f.sel, now, out);
    }

    /// Every fetch of `sel` ends (its owner changed).
    fn fail_sel(&mut self, conn: &mut Conn, sel: Selection, out: &mut Vec<ClipEvent>) {
        let now = Instant::now();
        let mut ids: Vec<u64> = self.fetches.iter().filter(|(_, f)| f.sel == sel).map(|(&id, _)| id).collect();
        ids.sort_unstable();
        for id in ids {
            let Some(f) = self.fetches.remove(&id) else { continue };
            self.release(&f, id, true, conn, now);
            if f.user {
                out.push(ClipEvent::Failed { fetch_id: id });
            }
        }
    }

    /// The owner's TARGETS are in: their names are asked, then `XOwns` is said.
    fn targets_read(&mut self, conn: &mut Conn, sel: Selection, gen: u64, data: &[u8], out: &mut Vec<ClipEvent>) {
        if gen != self.sels[sel.i()].x_gen {
            return;
        }
        let mut atoms: Vec<u32> = Vec::new();
        for c in data.as_chunks::<4>().0.iter().take(MAX_TARGETS) {
            let a = u32::from_le_bytes(*c);
            if a != 0 && !atoms.contains(&a) {
                atoms.push(a);
            }
        }
        for &a in &atoms {
            if !self.atom_names.contains_key(&a) && self.naming.insert(a) {
                let s = conn.get_atom_name(a);
                self.pend.insert(s, Pend::Name(a));
            }
        }
        self.sels[sel.i()].names_wait = Some((gen, atoms));
        self.try_announce(sel, out);
    }

    fn try_announce(&mut self, sel: Selection, out: &mut Vec<ClipEvent>) {
        let s = &self.sels[sel.i()];
        let Some((gen, atoms)) = &s.names_wait else { return };
        if *gen != s.x_gen {
            self.sels[sel.i()].names_wait = None;
            return;
        }
        if atoms.iter().any(|a| !self.atom_names.contains_key(a) && self.naming.contains(a)) {
            return;
        }
        let has = |a: u32| atoms.contains(&a);
        let (u, st) = (self.core.utf8, atom::STRING);
        let mut map: Vec<(String, u32)> = Vec::new();
        let mut add = |m: &str, t: u32| {
            if !map.iter().any(|(x, _)| x == m) {
                map.push((m.to_string(), t));
            }
        };
        if has(u) {
            add("text/plain;charset=utf-8", u);
            add("UTF8_STRING", u);
        }
        if has(st) {
            add("text/plain;charset=utf-8", st);
            add("text/plain", st);
            add("STRING", st);
        } else if has(u) {
            add("text/plain", u);
        }
        for a in atoms {
            if let Some(n) = self.atom_names.get(a) {
                if n.contains('/') && n.len() <= MAX_MIME_LEN {
                    add(n, *a);
                }
            }
        }
        let s = &mut self.sels[sel.i()];
        s.names_wait = None;
        s.x_said = true;
        out.push(ClipEvent::XOwns { selection: sel, mime_types: map.iter().map(|(m, _)| m.clone()).collect() });
        s.x_map = map;
    }
}
