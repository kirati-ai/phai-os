//! The window manager phai-display runs on Xwayland's `-wm` socket (ICCCM, EWMH, and
//! Xwayland's WL_SURFACE_ID ClientMessage).
//!
//! It does not reparent or draw frames: every top-level X window is one Wayland surface the
//! compositor places itself. The window manager holds SubstructureRedirect on the root, so
//! clients' MapWindow and ConfigureWindow on top-level windows come to it as requests, reads the
//! windows' properties, and tells the compositor what it needs to know as [`WmEvent`]s.
//!
//! **Asynchronous.** Nothing here waits for the server except [`Wm::new`]'s one round trip.
//! Property reads are GetProperty requests whose replies come later through
//! [`Conn::read_events`] and [`Wm::handle`]; each waiting read is remembered by its sequence
//! number with the window's generation, so a reply for a window destroyed meanwhile (even one
//! whose id was given again to a new window) is dropped.
//!
//! **Bounded.** At most one read per window and property is in flight; a property that changes
//! again meanwhile is read once more when the reply comes. Names are read up to 64 KiB, titles
//! cut at 512 characters and cleaned of control characters. Nothing here grows with time on its
//! own: a window's record goes with its DestroyNotify, a pending read with its reply or error.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::conn::{Conn, Error, Event};
use crate::proto::{atom, config, cw, err, mask, Attributes, Geometry, Property, Reply, XEvent};

/// The kinds of window of `_NET_WM_WINDOW_TYPE` (EWMH 5.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowKind {
    Normal,
    Dialog,
    Menu,
    DropdownMenu,
    PopupMenu,
    Tooltip,
    Notification,
    Splash,
    Utility,
    Toolbar,
    Dnd,
    Combo,
    Desktop,
    Dock,
}

/// What the compositor needs to know. Every event of a window comes after its `New` and
/// before its `Destroy`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WmEvent {
    /// A top-level window exists (created, adopted at start, or reparented to the root), at
    /// root coordinates.
    New { window: u32, override_redirect: bool, x: i16, y: i16, w: u16, h: u16 },
    /// WL_SURFACE_ID: the wl_surface object id on Xwayland's Wayland connection that shows the
    /// window. May come before or after `Map`.
    Surface { window: u32, surface: u32 },
    /// WL_SURFACE_SERIAL (newer Xwayland with xwayland_shell_v1): the serial the compositor
    /// matches with xwayland_surface_v1.set_serial.
    SurfaceSerial { window: u32, serial: u64 },
    /// The window is mapped (shown), after its properties were read: its Title, Class, Kind,
    /// Transient... came first.
    Map { window: u32 },
    Unmap { window: u32 },
    /// The window is gone (destroyed, or reparented away from the root).
    Destroy { window: u32 },
    /// An override-redirect window moved or resized, or a managed window's ConfigureRequest
    /// was granted (managed and mapped: the size only, the position stays the compositor's).
    Configure { window: u32, x: i16, y: i16, w: u16, h: u16 },
    /// The window's override-redirect flag changed before it was mapped.
    OverrideRedirect { window: u32, on: bool },
    /// `_NET_WM_NAME` (UTF-8) over `WM_NAME` (Latin-1; COMPOUND_TEXT read as Latin-1).
    Title { window: u32, title: String },
    /// `WM_CLASS`.
    Class { window: u32, instance: String, class: String },
    /// `WM_TRANSIENT_FOR`.
    Transient { window: u32, parent: Option<u32> },
    /// `_NET_WM_WINDOW_TYPE` (sent when it is not Normal, or changes); a managed window with
    /// WM_TRANSIENT_FOR and no type is a Dialog (EWMH).
    Kind { window: u32, kind: WindowKind },
    /// `WM_NORMAL_HINTS`' minimum (or base) and maximum size.
    SizeHints { window: u32, min: Option<(u16, u16)>, max: Option<(u16, u16)> },
    /// `_MOTIF_WM_HINTS`: false when the client draws its own frame (decorations 0).
    Decorations { window: u32, on: bool },
    /// `WM_HINTS`' urgency.
    Urgent { window: u32, on: bool },
    /// The client asks for fullscreen (`_NET_WM_STATE` message, or the property before map).
    Fullscreen { window: u32, on: bool },
    Maximize { window: u32, on: bool },
    /// `WM_CHANGE_STATE` IconicState.
    Minimize { window: u32 },
    /// `_NET_ACTIVE_WINDOW` request.
    Activate { window: u32 },
    /// `_NET_WM_MOVERESIZE`: None to move; else EWMH's edge 0-7 (top-left, top, top-right,
    /// right, bottom-right, bottom, bottom-left, left); a keyboard resize is 4.
    MoveResize { window: u32, edge: Option<u32> },
    /// `_NET_WM_MOVERESIZE_CANCEL`.
    MoveResizeCancel { window: u32 },
    /// `_NET_WM_PID`.
    Pid { window: u32, pid: u32 },
}

macro_rules! atoms {
    ($($f:ident = $n:literal,)*) => {
        /// The atoms the window manager interns, by name.
        #[allow(non_snake_case)]
        #[derive(Debug, Clone, Default)]
        pub struct Atoms { $(pub $f: u32,)* }
        impl Atoms {
            /// The names, in the order they are interned.
            pub const NAMES: &'static [&'static str] = &[$($n,)*];
            fn from_list(v: &[u32]) -> Atoms {
                let mut it = v.iter().copied();
                Atoms { $($f: it.next().unwrap_or(0),)* }
            }
        }
    };
}

atoms! {
    UTF8_STRING = "UTF8_STRING",
    COMPOUND_TEXT = "COMPOUND_TEXT",
    WM_PROTOCOLS = "WM_PROTOCOLS",
    WM_DELETE_WINDOW = "WM_DELETE_WINDOW",
    WM_TAKE_FOCUS = "WM_TAKE_FOCUS",
    WM_STATE = "WM_STATE",
    WM_CHANGE_STATE = "WM_CHANGE_STATE",
    WM_S0 = "WM_S0",
    _NET_WM_CM_S0 = "_NET_WM_CM_S0",
    _NET_SUPPORTED = "_NET_SUPPORTED",
    _NET_SUPPORTING_WM_CHECK = "_NET_SUPPORTING_WM_CHECK",
    _NET_WM_NAME = "_NET_WM_NAME",
    _NET_WM_PID = "_NET_WM_PID",
    _NET_WM_STATE = "_NET_WM_STATE",
    _NET_WM_STATE_FULLSCREEN = "_NET_WM_STATE_FULLSCREEN",
    _NET_WM_STATE_MAXIMIZED_VERT = "_NET_WM_STATE_MAXIMIZED_VERT",
    _NET_WM_STATE_MAXIMIZED_HORZ = "_NET_WM_STATE_MAXIMIZED_HORZ",
    _NET_WM_STATE_HIDDEN = "_NET_WM_STATE_HIDDEN",
    _NET_WM_STATE_FOCUSED = "_NET_WM_STATE_FOCUSED",
    _NET_ACTIVE_WINDOW = "_NET_ACTIVE_WINDOW",
    _NET_CLIENT_LIST = "_NET_CLIENT_LIST",
    _NET_CLIENT_LIST_STACKING = "_NET_CLIENT_LIST_STACKING",
    _NET_WM_MOVERESIZE = "_NET_WM_MOVERESIZE",
    _NET_FRAME_EXTENTS = "_NET_FRAME_EXTENTS",
    _NET_REQUEST_FRAME_EXTENTS = "_NET_REQUEST_FRAME_EXTENTS",
    _NET_WM_WINDOW_TYPE = "_NET_WM_WINDOW_TYPE",
    _NET_WM_WINDOW_TYPE_NORMAL = "_NET_WM_WINDOW_TYPE_NORMAL",
    _NET_WM_WINDOW_TYPE_DIALOG = "_NET_WM_WINDOW_TYPE_DIALOG",
    _NET_WM_WINDOW_TYPE_MENU = "_NET_WM_WINDOW_TYPE_MENU",
    _NET_WM_WINDOW_TYPE_DROPDOWN_MENU = "_NET_WM_WINDOW_TYPE_DROPDOWN_MENU",
    _NET_WM_WINDOW_TYPE_POPUP_MENU = "_NET_WM_WINDOW_TYPE_POPUP_MENU",
    _NET_WM_WINDOW_TYPE_TOOLTIP = "_NET_WM_WINDOW_TYPE_TOOLTIP",
    _NET_WM_WINDOW_TYPE_NOTIFICATION = "_NET_WM_WINDOW_TYPE_NOTIFICATION",
    _NET_WM_WINDOW_TYPE_SPLASH = "_NET_WM_WINDOW_TYPE_SPLASH",
    _NET_WM_WINDOW_TYPE_UTILITY = "_NET_WM_WINDOW_TYPE_UTILITY",
    _NET_WM_WINDOW_TYPE_TOOLBAR = "_NET_WM_WINDOW_TYPE_TOOLBAR",
    _NET_WM_WINDOW_TYPE_DND = "_NET_WM_WINDOW_TYPE_DND",
    _NET_WM_WINDOW_TYPE_COMBO = "_NET_WM_WINDOW_TYPE_COMBO",
    _NET_WM_WINDOW_TYPE_DESKTOP = "_NET_WM_WINDOW_TYPE_DESKTOP",
    _NET_WM_WINDOW_TYPE_DOCK = "_NET_WM_WINDOW_TYPE_DOCK",
    _MOTIF_WM_HINTS = "_MOTIF_WM_HINTS",
    WL_SURFACE_ID = "WL_SURFACE_ID",
    WL_SURFACE_SERIAL = "WL_SURFACE_SERIAL",
}

/// The properties read from each window; the index is its bit in `reading`/`dirty`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prop {
    WmName,
    NetWmName,
    WmClass,
    Transient,
    Type,
    NormalHints,
    Hints,
    Protocols,
    NetState,
    Pid,
    Motif,
}

const PROPS: [Prop; 11] = [
    Prop::WmName,
    Prop::NetWmName,
    Prop::WmClass,
    Prop::Transient,
    Prop::Type,
    Prop::NormalHints,
    Prop::Hints,
    Prop::Protocols,
    Prop::NetState,
    Prop::Pid,
    Prop::Motif,
];

impl Prop {
    fn bit(self) -> u16 {
        1 << (self as u16)
    }
    /// How much is read, in 4-byte units: names up to 64 KiB, lists up to 64 atoms.
    fn long_length(self) -> u32 {
        match self {
            Prop::WmName | Prop::NetWmName => 16384,
            Prop::WmClass => 1024,
            Prop::Transient | Prop::Pid => 1,
            Prop::Type | Prop::Protocols | Prop::NetState => 64,
            Prop::NormalHints => 18,
            Prop::Hints => 9,
            Prop::Motif => 5,
        }
    }
}

/// Longest title kept, in characters.
pub const MAX_TITLE: usize = 512;
/// Longest WM_CLASS part kept, in characters.
pub const MAX_CLASS: usize = 256;
/// Events of windows not known yet (WL_SURFACE_ID before the window's New) kept at most.
pub const MAX_EARLY: usize = 256;
/// Other `_NET_WM_STATE` atoms of a client (ABOVE, MODAL...) kept and written back at most.
const MAX_EXTRA_STATES: usize = 16;

/// A minimum or maximum size from WM_NORMAL_HINTS.
type Size = Option<(u16, u16)>;

/// A window the window manager knows.
#[derive(Debug, Default)]
struct Win {
    gen: u64,
    or: bool,
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    /// Mapped, as the server says.
    mapped: bool,
    /// `Map` was sent to the compositor.
    map_sent: bool,
    /// Mapped through this window manager (WM_STATE Normal or Iconic).
    managed: bool,
    initial_reads: u8,
    reading: u16,
    dirty: u16,
    surface: Option<u32>,
    wm_name: Option<String>,
    net_name: Option<String>,
    title_sent: Option<String>,
    class: Option<(String, String)>,
    transient: Option<u32>,
    net_type: Option<WindowKind>,
    kind_sent: Option<WindowKind>,
    hints_sent: Option<(Size, Size)>,
    pid: Option<u32>,
    delete_window: bool,
    take_focus: bool,
    input: bool,
    urgent: bool,
    decorations: bool,
    asked_fullscreen: bool,
    asked_maximized: bool,
    fullscreen: bool,
    maximized: bool,
    minimized: bool,
    focused: bool,
    extra_states: Vec<u32>,
    manage_stamp: u64,
    stack_stamp: u64,
}

/// A window found at start (or reparented to the root) whose attributes and geometry are
/// still on their way.
#[derive(Debug, Default)]
struct Adopt {
    attrs: Option<Attributes>,
    geom: Option<Geometry>,
    mapped: bool,
    map_requested: bool,
}

/// What a waiting reply is for.
#[derive(Debug, Clone, Copy)]
enum Pend {
    Prop { window: u32, gen: u64, prop: Prop, initial: bool },
    Attrs(u32),
    Geom(u32),
}

/// The window manager's state.
pub struct Wm {
    atoms: Atoms,
    root: u32,
    check: u32,
    windows: HashMap<u32, Win>,
    adopting: HashMap<u32, Adopt>,
    pending: HashMap<u64, Pend>,
    early: VecDeque<(u32, WmEvent)>,
    gen: u64,
    stamp: u64,
    focused: Option<u32>,
    /// The last server time seen (PropertyNotify), for WM_TAKE_FOCUS and WM_DELETE_WINDOW.
    time: u32,
    list_dirty: bool,
    xres: Option<u8>,
}

impl Wm {
    /// Becomes the window manager on the root: selects SubstructureRedirect,
    /// SubstructureNotify and PropertyChange there, interns every atom it uses and asks for the
    /// root's children in one round trip, makes the `_NET_SUPPORTING_WM_CHECK` window (with
    /// `_NET_WM_NAME` "phai-display"), writes `_NET_SUPPORTED`, takes the WM_S0 and
    /// _NET_WM_CM_S0 selections, and starts adopting the windows that were there before it
    /// (their `New`, and `Map` for mapped ones, come through [`Wm::handle`]).
    ///
    /// [`Error::OtherWm`] when another client holds SubstructureRedirect on the root.
    pub fn new(conn: &mut Conn) -> Result<Wm, Error> {
        let root = conn.root();
        let sel = conn.change_window_attributes(
            root,
            &[(cw::EVENT_MASK, mask::SUBSTRUCTURE_REDIRECT | mask::SUBSTRUCTURE_NOTIFY | mask::PROPERTY_CHANGE)],
        );
        let first = conn.last_sent() + 1;
        for name in Atoms::NAMES {
            conn.intern_atom(false, name);
        }
        let ext = conn.query_extension(crate::proto::composite::NAME);
        let ext_res = conn.query_extension(crate::proto::xres::NAME);
        let tree = conn.query_tree(root);
        let got = conn.roundtrip(tree)?;
        let mut composite = None;
        let mut xres = None;
        let mut list = vec![0u32; Atoms::NAMES.len()];
        let mut children = Vec::new();
        for ev in got {
            match ev {
                Event::Error(e) if e.seq == sel => {
                    return Err(if e.code == err::ACCESS { Error::OtherWm } else { Error::Protocol(format!("selecting the root's events: X error {}", e.code)) });
                }
                Event::Error(e) => return Err(Error::Protocol(format!("X error {} for request {} while starting", e.code, e.seq))),
                Event::Reply { seq, reply: Reply::Atom(a) } if seq >= first && seq < first + list.len() as u64 => {
                    list[(seq - first) as usize] = a;
                }
                Event::Reply { seq, reply: Reply::Tree { children: c, .. } } if seq == tree => children = c,
                Event::Reply { seq, reply: Reply::Extension { present, major_opcode, .. } } if seq == ext => composite = present.then_some(major_opcode),
                Event::Reply { seq, reply: Reply::Extension { present, major_opcode, .. } } if seq == ext_res => xres = present.then_some(major_opcode),
                _ => {}
            }
        }
        if let Some(i) = list.iter().position(|&a| a == 0) {
            return Err(Error::Protocol(format!("no atom for {}", Atoms::NAMES[i])));
        }
        let atoms = Atoms::from_list(&list);
        // the root's children redirected (Composite, manual), as Xwayland's rootless mode needs of
        // its window manager: only a redirected window gets a wl_surface (and WL_SURFACE_ID). An X
        // server without Composite (not Xwayland) is managed all the same, with no surfaces.
        if let Some(op) = composite {
            conn.composite_query_version(op);
            conn.composite_redirect_subwindows(op, root);
        }
        let check = conn.new_id().ok_or_else(|| Error::Protocol("no resource id left".into()))?;
        conn.create_window(0, check, root, -100, -100, 1, 1, 0, 2, 0, &[(cw::OVERRIDE_REDIRECT, 1)]);
        conn.change_property32(check, atoms._NET_SUPPORTING_WM_CHECK, atom::WINDOW, &[check]);
        conn.change_property(check, atoms._NET_WM_NAME, atoms.UTF8_STRING, 8, b"phai-display");
        conn.change_property32(root, atoms._NET_SUPPORTING_WM_CHECK, atom::WINDOW, &[check]);
        let supported = [
            atoms._NET_SUPPORTED,
            atoms._NET_SUPPORTING_WM_CHECK,
            atoms._NET_WM_NAME,
            atoms._NET_WM_PID,
            atoms._NET_WM_STATE,
            atoms._NET_WM_STATE_FULLSCREEN,
            atoms._NET_WM_STATE_MAXIMIZED_VERT,
            atoms._NET_WM_STATE_MAXIMIZED_HORZ,
            atoms._NET_WM_STATE_HIDDEN,
            atoms._NET_WM_STATE_FOCUSED,
            atoms._NET_ACTIVE_WINDOW,
            atoms._NET_CLIENT_LIST,
            atoms._NET_CLIENT_LIST_STACKING,
            atoms._NET_WM_MOVERESIZE,
            atoms._NET_FRAME_EXTENTS,
            atoms._NET_REQUEST_FRAME_EXTENTS,
            atoms._NET_WM_WINDOW_TYPE,
            atoms._NET_WM_WINDOW_TYPE_NORMAL,
            atoms._NET_WM_WINDOW_TYPE_DIALOG,
            atoms._NET_WM_WINDOW_TYPE_MENU,
            atoms._NET_WM_WINDOW_TYPE_DROPDOWN_MENU,
            atoms._NET_WM_WINDOW_TYPE_POPUP_MENU,
            atoms._NET_WM_WINDOW_TYPE_TOOLTIP,
            atoms._NET_WM_WINDOW_TYPE_NOTIFICATION,
            atoms._NET_WM_WINDOW_TYPE_SPLASH,
            atoms._NET_WM_WINDOW_TYPE_UTILITY,
            atoms._NET_WM_WINDOW_TYPE_TOOLBAR,
            atoms._NET_WM_WINDOW_TYPE_DND,
            atoms._NET_WM_WINDOW_TYPE_COMBO,
            atoms._NET_WM_WINDOW_TYPE_DESKTOP,
            atoms._NET_WM_WINDOW_TYPE_DOCK,
        ];
        conn.change_property32(root, atoms._NET_SUPPORTED, atom::ATOM, &supported);
        conn.change_property32(root, atoms._NET_ACTIVE_WINDOW, atom::WINDOW, &[0]);
        conn.change_property32(root, atoms._NET_CLIENT_LIST, atom::WINDOW, &[]);
        conn.change_property32(root, atoms._NET_CLIENT_LIST_STACKING, atom::WINDOW, &[]);
        conn.set_selection_owner(check, atoms.WM_S0, 0);
        conn.set_selection_owner(check, atoms._NET_WM_CM_S0, 0);

        let mut wm = Wm {
            atoms,
            root,
            check,
            windows: HashMap::new(),
            adopting: HashMap::new(),
            pending: HashMap::new(),
            early: VecDeque::new(),
            gen: 0,
            stamp: 0,
            focused: None,
            time: 0,
            list_dirty: false,
            xres,
        };
        // Windows made after our selection already have their CreateNotify (or ReparentNotify)
        // waiting: those are handled as events; the older ones are adopted.
        let mut seen = HashSet::new();
        for ev in conn.queued() {
            match ev {
                Event::X { ev: XEvent::CreateNotify { window, .. }, .. } => {
                    seen.insert(*window);
                }
                Event::X { ev: XEvent::ReparentNotify { window, .. }, .. } => {
                    seen.insert(*window);
                }
                _ => {}
            }
        }
        for c in children {
            if c != check && !seen.contains(&c) {
                wm.adopt(conn, c, false);
            }
        }
        conn.flush()?;
        Ok(wm)
    }

    /// The atoms, as interned.
    pub fn atoms(&self) -> &Atoms {
        &self.atoms
    }

    /// The `_NET_SUPPORTING_WM_CHECK` window.
    pub fn check_window(&self) -> u32 {
        self.check
    }

    /// The windows known (top-level, including override-redirect ones).
    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    /// Replies still awaited by the window manager.
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// The wl_surface id of a window, once WL_SURFACE_ID said it.
    pub fn surface_of(&self, window: u32) -> Option<u32> {
        self.windows.get(&window).and_then(|w| w.surface)
    }

    /// The window given focus last by [`Wm::focus`].
    /// The X-Resource extension's major opcode, when the server has it (Xwayland does).
    pub fn xres_opcode(&self) -> Option<u8> {
        self.xres
    }

    pub fn focused(&self) -> Option<u32> {
        self.focused
    }

    /// True when the window is mapped through the window manager (not override-redirect).
    pub fn is_managed(&self, window: u32) -> bool {
        self.windows.get(&window).is_some_and(|w| w.managed)
    }

    fn next_stamp(&mut self) -> u64 {
        self.stamp += 1;
        self.stamp
    }

    fn adopt(&mut self, conn: &mut Conn, window: u32, map_requested: bool) {
        if self.adopting.contains_key(&window) || self.windows.contains_key(&window) || window == self.check {
            return;
        }
        let a = conn.get_window_attributes(window);
        self.pending.insert(a, Pend::Attrs(window));
        let g = conn.get_geometry(window);
        self.pending.insert(g, Pend::Geom(window));
        self.adopting.insert(window, Adopt { map_requested, ..Adopt::default() });
    }

    fn finish_adopt(&mut self, conn: &mut Conn, window: u32, out: &mut Vec<WmEvent>) {
        let ready = matches!(self.adopting.get(&window), Some(a) if a.attrs.is_some() && a.geom.is_some());
        if !ready {
            return;
        }
        let a = self.adopting.remove(&window).unwrap();
        let (attrs, g) = (a.attrs.unwrap(), a.geom.unwrap());
        self.new_window(conn, window, attrs.override_redirect, g.x, g.y, g.w, g.h, out);
        if a.mapped {
            if let Some(w) = self.windows.get_mut(&window) {
                w.mapped = true;
            }
            if !attrs.override_redirect {
                self.manage(conn, window, false);
            }
        } else if a.map_requested {
            self.manage(conn, window, true);
        }
        self.maybe_map(window, out);
    }

    #[allow(clippy::too_many_arguments)]
    fn new_window(&mut self, conn: &mut Conn, window: u32, or: bool, x: i16, y: i16, w: u16, h: u16, out: &mut Vec<WmEvent>) {
        self.gen += 1;
        let win = Win { gen: self.gen, or, x, y, w, h, input: true, decorations: true, ..Win::default() };
        self.windows.insert(window, win);
        out.push(WmEvent::New { window, override_redirect: or, x, y, w, h });
        // Selected before the reads: a change after this is notified, one before is read.
        conn.change_window_attributes(window, &[(cw::EVENT_MASK, mask::PROPERTY_CHANGE)]);
        for p in PROPS {
            self.read_prop(conn, window, p, true);
        }
        if !self.early.is_empty() {
            let mut keep = VecDeque::with_capacity(self.early.len());
            for (w, ev) in self.early.drain(..) {
                if w == window {
                    if let WmEvent::Surface { surface, .. } = ev {
                        if let Some(win) = self.windows.get_mut(&window) {
                            win.surface = Some(surface);
                        }
                    }
                    out.push(ev);
                } else {
                    keep.push_back((w, ev));
                }
            }
            self.early = keep;
        }
    }

    fn read_prop(&mut self, conn: &mut Conn, window: u32, prop: Prop, initial: bool) {
        let Some(win) = self.windows.get_mut(&window) else { return };
        if win.reading & prop.bit() != 0 {
            win.dirty |= prop.bit();
            return;
        }
        win.reading |= prop.bit();
        if initial {
            win.initial_reads += 1;
        }
        let gen = win.gen;
        let a = &self.atoms;
        let property = match prop {
            Prop::WmName => atom::WM_NAME,
            Prop::NetWmName => a._NET_WM_NAME,
            Prop::WmClass => atom::WM_CLASS,
            Prop::Transient => atom::WM_TRANSIENT_FOR,
            Prop::Type => a._NET_WM_WINDOW_TYPE,
            Prop::NormalHints => atom::WM_NORMAL_HINTS,
            Prop::Hints => atom::WM_HINTS,
            Prop::Protocols => a.WM_PROTOCOLS,
            Prop::NetState => a._NET_WM_STATE,
            Prop::Pid => a._NET_WM_PID,
            Prop::Motif => a._MOTIF_WM_HINTS,
        };
        let seq = conn.get_property(window, property, 0, 0, prop.long_length());
        self.pending.insert(seq, Pend::Prop { window, gen, prop, initial });
    }

    fn prop_of_atom(&self, at: u32) -> Option<Prop> {
        let a = &self.atoms;
        Some(match at {
            atom::WM_NAME => Prop::WmName,
            atom::WM_CLASS => Prop::WmClass,
            atom::WM_TRANSIENT_FOR => Prop::Transient,
            atom::WM_NORMAL_HINTS => Prop::NormalHints,
            atom::WM_HINTS => Prop::Hints,
            x if x == a._NET_WM_NAME => Prop::NetWmName,
            x if x == a._NET_WM_WINDOW_TYPE => Prop::Type,
            x if x == a.WM_PROTOCOLS => Prop::Protocols,
            x if x == a._NET_WM_STATE => Prop::NetState,
            x if x == a._NET_WM_PID => Prop::Pid,
            x if x == a._MOTIF_WM_HINTS => Prop::Motif,
            _ => return None,
        })
    }

    /// Sends `Map` once the window is mapped and its first property reads are in.
    fn maybe_map(&mut self, window: u32, out: &mut Vec<WmEvent>) {
        if let Some(w) = self.windows.get_mut(&window) {
            if w.mapped && w.initial_reads == 0 && !w.map_sent {
                w.map_sent = true;
                out.push(WmEvent::Map { window });
            }
        }
    }

    /// Takes a window as managed: WM_STATE Normal, `_NET_FRAME_EXTENTS` 0, and MapWindow.
    fn manage(&mut self, conn: &mut Conn, window: u32, map: bool) {
        let (s1, s2) = (self.next_stamp(), self.next_stamp());
        let Some(w) = self.windows.get_mut(&window) else { return };
        w.managed = true;
        w.minimized = false;
        w.manage_stamp = s1;
        w.stack_stamp = s2;
        self.list_dirty = true;
        conn.change_property32(window, self.atoms.WM_STATE, self.atoms.WM_STATE, &[1, 0]);
        conn.change_property32(window, self.atoms._NET_FRAME_EXTENTS, atom::CARDINAL, &[0, 0, 0, 0]);
        if map {
            conn.map_window(window);
        }
    }

    /// One X message handled (see the module's notes); returns what the compositor needs to know.
    pub fn handle(&mut self, conn: &mut Conn, ev: &Event) -> Vec<WmEvent> {
        let mut out = Vec::new();
        match ev {
            Event::Reply { seq, reply } => {
                if let Some(p) = self.pending.remove(seq) {
                    self.reply(conn, p, Some(reply), &mut out);
                }
            }
            Event::Error(e) => {
                if let Some(p) = self.pending.remove(&e.seq) {
                    self.reply(conn, p, None, &mut out);
                }
            }
            Event::X { sent, ev, .. } => self.event(conn, *sent, ev, &mut out),
        }
        out
    }

    fn reply(&mut self, conn: &mut Conn, p: Pend, reply: Option<&Reply>, out: &mut Vec<WmEvent>) {
        match p {
            Pend::Attrs(window) => match reply {
                Some(Reply::Attributes(a)) => {
                    if let Some(ad) = self.adopting.get_mut(&window) {
                        ad.attrs = Some(*a);
                        ad.mapped = a.map_state != 0;
                    }
                    self.finish_adopt(conn, window, out);
                }
                _ => {
                    self.adopting.remove(&window);
                }
            },
            Pend::Geom(window) => match reply {
                Some(Reply::Geometry(g)) => {
                    if let Some(ad) = self.adopting.get_mut(&window) {
                        ad.geom = Some(*g);
                    }
                    self.finish_adopt(conn, window, out);
                }
                _ => {
                    self.adopting.remove(&window);
                }
            },
            Pend::Prop { window, gen, prop, initial } => {
                let Some(w) = self.windows.get_mut(&window) else { return };
                if w.gen != gen {
                    return;
                }
                w.reading &= !prop.bit();
                if initial {
                    w.initial_reads = w.initial_reads.saturating_sub(1);
                }
                let again = w.dirty & prop.bit() != 0;
                w.dirty &= !prop.bit();
                let empty = Property::default();
                let value = match reply {
                    Some(Reply::Property(v)) => v,
                    _ => &empty,
                };
                self.apply(window, prop, value, out);
                if again {
                    self.read_prop(conn, window, prop, false);
                }
                self.maybe_map(window, out);
            }
        }
    }

    /// A property's new value, compared with what was said before.
    fn apply(&mut self, window: u32, prop: Prop, v: &Property, out: &mut Vec<WmEvent>) {
        let a = &self.atoms;
        let (utf8, compound) = (a.UTF8_STRING, a.COMPOUND_TEXT);
        let kind_of = |at: u32| -> Option<WindowKind> {
            Some(match at {
                x if x == a._NET_WM_WINDOW_TYPE_NORMAL => WindowKind::Normal,
                x if x == a._NET_WM_WINDOW_TYPE_DIALOG => WindowKind::Dialog,
                x if x == a._NET_WM_WINDOW_TYPE_MENU => WindowKind::Menu,
                x if x == a._NET_WM_WINDOW_TYPE_DROPDOWN_MENU => WindowKind::DropdownMenu,
                x if x == a._NET_WM_WINDOW_TYPE_POPUP_MENU => WindowKind::PopupMenu,
                x if x == a._NET_WM_WINDOW_TYPE_TOOLTIP => WindowKind::Tooltip,
                x if x == a._NET_WM_WINDOW_TYPE_NOTIFICATION => WindowKind::Notification,
                x if x == a._NET_WM_WINDOW_TYPE_SPLASH => WindowKind::Splash,
                x if x == a._NET_WM_WINDOW_TYPE_UTILITY => WindowKind::Utility,
                x if x == a._NET_WM_WINDOW_TYPE_TOOLBAR => WindowKind::Toolbar,
                x if x == a._NET_WM_WINDOW_TYPE_DND => WindowKind::Dnd,
                x if x == a._NET_WM_WINDOW_TYPE_COMBO => WindowKind::Combo,
                x if x == a._NET_WM_WINDOW_TYPE_DESKTOP => WindowKind::Desktop,
                x if x == a._NET_WM_WINDOW_TYPE_DOCK => WindowKind::Dock,
                _ => return None,
            })
        };
        let (fs_atom, mv, mh, hidden, focused_atom) = (
            a._NET_WM_STATE_FULLSCREEN,
            a._NET_WM_STATE_MAXIMIZED_VERT,
            a._NET_WM_STATE_MAXIMIZED_HORZ,
            a._NET_WM_STATE_HIDDEN,
            a._NET_WM_STATE_FOCUSED,
        );
        let (del, take) = (a.WM_DELETE_WINDOW, a.WM_TAKE_FOCUS);
        let root = self.root;
        let Some(w) = self.windows.get_mut(&window) else { return };
        match prop {
            Prop::WmName | Prop::NetWmName => {
                let name = text(v, utf8, compound, MAX_TITLE);
                if prop == Prop::WmName {
                    w.wm_name = name;
                } else {
                    w.net_name = name;
                }
                let title = w.net_name.clone().or_else(|| w.wm_name.clone()).unwrap_or_default();
                if w.title_sent.as_ref() != Some(&title) && !(w.title_sent.is_none() && title.is_empty()) {
                    w.title_sent = Some(title.clone());
                    out.push(WmEvent::Title { window, title });
                }
            }
            Prop::WmClass => {
                let class = if v.format == 8 && v.kind != 0 {
                    let mut parts = v.value.split(|&b| b == 0);
                    let instance = clean(&latin1(parts.next().unwrap_or(&[])), MAX_CLASS);
                    let class = clean(&latin1(parts.next().unwrap_or(&[])), MAX_CLASS);
                    Some((instance, class))
                } else {
                    None
                };
                if class != w.class {
                    let (instance, c) = class.clone().unwrap_or_default();
                    w.class = class;
                    out.push(WmEvent::Class { window, instance, class: c });
                }
            }
            Prop::Transient => {
                let parent = v.u32s().first().copied().filter(|&p| p != 0 && p != window && p != root);
                if parent != w.transient {
                    w.transient = parent;
                    out.push(WmEvent::Transient { window, parent });
                }
                update_kind(window, w, out);
            }
            Prop::Type => {
                w.net_type = v.u32s().into_iter().find_map(kind_of);
                update_kind(window, w, out);
            }
            Prop::NormalHints => {
                let h = v.u32s();
                let get = |i: usize| h.get(i).copied().unwrap_or(0);
                let flags = get(0);
                let size = |wi: usize, hi: usize| {
                    let (x, y) = (get(wi) as i32, get(hi) as i32);
                    (x > 0 && y > 0).then(|| (x.min(65535) as u16, y.min(65535) as u16))
                };
                let min = if flags & 16 != 0 { size(5, 6) } else if flags & 256 != 0 { size(15, 16) } else { None };
                let max = if flags & 32 != 0 { size(7, 8) } else { None };
                let now = (min, max);
                let before = w.hints_sent.unwrap_or((None, None));
                if now != before {
                    w.hints_sent = Some(now);
                    out.push(WmEvent::SizeHints { window, min, max });
                }
            }
            Prop::Hints => {
                let h = v.u32s();
                let flags = h.first().copied().unwrap_or(0);
                w.input = if flags & 1 != 0 && h.len() > 1 { h[1] != 0 } else { true };
                let urgent = flags & 256 != 0;
                if urgent != w.urgent {
                    w.urgent = urgent;
                    out.push(WmEvent::Urgent { window, on: urgent });
                }
            }
            Prop::Protocols => {
                let p = v.u32s();
                w.delete_window = p.contains(&del);
                w.take_focus = p.contains(&take);
            }
            Prop::NetState => {
                // The client's wishes before it is mapped (EWMH 5.7). Once it is managed the
                // property is ours and its PropertyNotify starts no read; a read already on its
                // way still tells what the client set before.
                let s = v.u32s();
                let fs = s.contains(&fs_atom);
                let max = s.contains(&mv) && s.contains(&mh);
                w.extra_states = s
                    .iter()
                    .copied()
                    .filter(|&x| x != 0 && ![fs_atom, mv, mh, hidden, focused_atom].contains(&x))
                    .take(MAX_EXTRA_STATES)
                    .collect();
                if fs != w.asked_fullscreen {
                    w.asked_fullscreen = fs;
                    out.push(WmEvent::Fullscreen { window, on: fs });
                }
                if max != w.asked_maximized {
                    w.asked_maximized = max;
                    out.push(WmEvent::Maximize { window, on: max });
                }
            }
            Prop::Pid => {
                let pid = v.u32s().first().copied().filter(|&p| p != 0);
                if pid != w.pid {
                    w.pid = pid;
                    if let Some(pid) = pid {
                        out.push(WmEvent::Pid { window, pid });
                    }
                }
            }
            Prop::Motif => {
                let m = v.u32s();
                let on = if m.len() >= 3 && m[0] & 2 != 0 { m[2] != 0 } else { true };
                if on != w.decorations {
                    w.decorations = on;
                    out.push(WmEvent::Decorations { window, on });
                }
            }
        }
    }

    fn event(&mut self, conn: &mut Conn, sent: bool, ev: &XEvent, out: &mut Vec<WmEvent>) {
        match *ev {
            XEvent::CreateNotify { parent, window, x, y, w, h, override_redirect, .. } => {
                if parent != self.root || window == self.check || self.windows.contains_key(&window) || self.adopting.contains_key(&window) {
                    return;
                }
                self.new_window(conn, window, override_redirect, x, y, w, h, out);
            }
            XEvent::DestroyNotify { window, .. } => self.forget(window, out),
            XEvent::ReparentNotify { window, parent, .. } => {
                if parent == self.root {
                    self.adopt(conn, window, false);
                } else {
                    self.forget(window, out);
                }
            }
            XEvent::UnmapNotify { window, .. } => {
                // A synthetic UnmapNotify (ICCCM 4.1.4) is the client withdrawing a window that
                // the server will also unmap, or has; the real one does the work.
                if sent {
                    return;
                }
                if let Some(a) = self.adopting.get_mut(&window) {
                    a.mapped = false;
                }
                let Some(w) = self.windows.get_mut(&window) else { return };
                w.mapped = false;
                if w.managed {
                    w.managed = false;
                    w.fullscreen = false;
                    w.maximized = false;
                    w.minimized = false;
                    w.focused = false;
                    w.asked_fullscreen = false;
                    w.asked_maximized = false;
                    self.list_dirty = true;
                    conn.delete_property(window, self.atoms.WM_STATE);
                    conn.delete_property(window, self.atoms._NET_WM_STATE);
                }
                if w.map_sent {
                    w.map_sent = false;
                    out.push(WmEvent::Unmap { window });
                }
                if self.focused == Some(window) {
                    self.focused = None;
                }
            }
            XEvent::MapNotify { window, override_redirect, .. } => {
                if sent {
                    return;
                }
                if let Some(a) = self.adopting.get_mut(&window) {
                    a.mapped = true;
                }
                let Some(w) = self.windows.get_mut(&window) else { return };
                w.mapped = true;
                if w.or != override_redirect {
                    w.or = override_redirect;
                    out.push(WmEvent::OverrideRedirect { window, on: override_redirect });
                }
                if !override_redirect && !w.managed {
                    self.manage(conn, window, false);
                }
                self.maybe_map(window, out);
            }
            XEvent::MapRequest { window, .. } => {
                if let Some(a) = self.adopting.get_mut(&window) {
                    a.map_requested = true;
                } else if self.windows.contains_key(&window) {
                    self.manage(conn, window, true);
                } else {
                    self.adopt(conn, window, true);
                }
            }
            XEvent::ConfigureNotify { window, x, y, w: cw_, h, override_redirect, .. } => {
                if sent {
                    return;
                }
                if let Some(a) = self.adopting.get_mut(&window) {
                    if let Some(g) = a.geom.as_mut() {
                        (g.x, g.y, g.w, g.h) = (x, y, cw_, h);
                    }
                }
                let Some(w) = self.windows.get_mut(&window) else { return };
                let changed = (w.x, w.y, w.w, w.h) != (x, y, cw_, h);
                (w.x, w.y, w.w, w.h) = (x, y, cw_, h);
                // a menu that became one after it was made (Tk's) moves itself before it is mapped: said now, or
                // where it went would be lost
                if !w.managed && w.or != override_redirect {
                    w.or = override_redirect;
                    out.push(WmEvent::OverrideRedirect { window, on: override_redirect });
                }
                if w.or && changed {
                    out.push(WmEvent::Configure { window, x, y, w: cw_, h });
                }
            }
            XEvent::ConfigureRequest { window, stack_mode, sibling, x, y, w: rw, h: rh, border, mask: m, .. } => {
                self.configure_request(conn, window, stack_mode, sibling, x, y, rw, rh, border, m, out);
            }
            XEvent::PropertyNotify { window, atom: at, time, .. } => {
                self.time = time;
                if window == self.root {
                    return;
                }
                let Some(p) = self.prop_of_atom(at) else { return };
                let Some(w) = self.windows.get(&window) else { return };
                if p == Prop::NetState && w.managed {
                    return;
                }
                self.read_prop(conn, window, p, false);
            }
            XEvent::ClientMessage { window, format, kind, ref data } => {
                if format != 32 {
                    return;
                }
                self.client_message(conn, window, kind, XEvent::data32(data), out);
            }
            _ => {}
        }
    }

    /// A window leaves: destroyed, or no longer a child of the root.
    fn forget(&mut self, window: u32, out: &mut Vec<WmEvent>) {
        self.adopting.remove(&window);
        if !self.early.is_empty() {
            self.early.retain(|(w, _)| *w != window);
        }
        if let Some(w) = self.windows.remove(&window) {
            if w.managed {
                self.list_dirty = true;
            }
            if self.focused == Some(window) {
                self.focused = None;
            }
            out.push(WmEvent::Destroy { window });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn configure_request(&mut self, conn: &mut Conn, window: u32, stack_mode: u8, sibling: u32, x: i16, y: i16, rw: u16, rh: u16, border: u16, m: u16, out: &mut Vec<WmEvent>) {
        let (rw, rh) = (rw.max(1), rh.max(1));
        match self.windows.get_mut(&window) {
            Some(w) if w.managed && w.mapped => {
                // ICCCM 4.1.5: the size as asked, the position ours, and a synthetic
                // ConfigureNotify so the client knows where it is. One that fills the screen keeps its
                // size, and is told so the same way.
                let held = w.fullscreen || w.maximized;
                if m & config::WIDTH != 0 && !held {
                    w.w = rw;
                }
                if m & config::HEIGHT != 0 && !held {
                    w.h = rh;
                }
                let (x, y, cw_, ch) = (w.x, w.y, w.w, w.h);
                conn.configure_window(
                    window,
                    &[(config::X, x as i32 as u32), (config::Y, y as i32 as u32), (config::WIDTH, u32::from(cw_)), (config::HEIGHT, u32::from(ch)), (config::BORDER_WIDTH, 0)],
                );
                conn.send_event(false, window, mask::STRUCTURE_NOTIFY, &crate::proto::configure_notify(window, x, y, cw_, ch, 0));
                if !held {
                    out.push(WmEvent::Configure { window, x, y, w: cw_, h: ch });
                }
            }
            known => {
                // Override-redirect, unmapped or not yet known: as asked.
                let mut v: Vec<(u16, u32)> = Vec::with_capacity(7);
                if m & config::X != 0 {
                    v.push((config::X, x as i32 as u32));
                }
                if m & config::Y != 0 {
                    v.push((config::Y, y as i32 as u32));
                }
                if m & config::WIDTH != 0 {
                    v.push((config::WIDTH, u32::from(rw)));
                }
                if m & config::HEIGHT != 0 {
                    v.push((config::HEIGHT, u32::from(rh)));
                }
                if m & config::BORDER_WIDTH != 0 {
                    v.push((config::BORDER_WIDTH, u32::from(border)));
                }
                if m & config::SIBLING != 0 && m & config::STACK_MODE != 0 {
                    v.push((config::SIBLING, sibling));
                }
                if m & config::STACK_MODE != 0 {
                    v.push((config::STACK_MODE, u32::from(stack_mode.min(4))));
                }
                conn.configure_window(window, &v);
                if let Some(w) = known {
                    if m & config::X != 0 {
                        w.x = x;
                    }
                    if m & config::Y != 0 {
                        w.y = y;
                    }
                    if m & config::WIDTH != 0 {
                        w.w = rw;
                    }
                    if m & config::HEIGHT != 0 {
                        w.h = rh;
                    }
                    if !w.or && m & (config::X | config::Y | config::WIDTH | config::HEIGHT) != 0 {
                        out.push(WmEvent::Configure { window, x: w.x, y: w.y, w: w.w, h: w.h });
                    }
                }
            }
        }
    }

    fn client_message(&mut self, conn: &mut Conn, window: u32, kind: u32, d: [u32; 5], out: &mut Vec<WmEvent>) {
        let a = &self.atoms;
        if kind == a.WL_SURFACE_ID || kind == a.WL_SURFACE_SERIAL {
            let ev = if kind == a.WL_SURFACE_ID {
                WmEvent::Surface { window, surface: d[0] }
            } else {
                WmEvent::SurfaceSerial { window, serial: u64::from(d[0]) | (u64::from(d[1]) << 32) }
            };
            match self.windows.get_mut(&window) {
                Some(w) => {
                    if let WmEvent::Surface { surface, .. } = ev {
                        w.surface = Some(surface);
                    }
                    out.push(ev);
                }
                None => {
                    if self.early.len() >= MAX_EARLY {
                        self.early.pop_front();
                    }
                    self.early.push_back((window, ev));
                }
            }
        } else if kind == a._NET_REQUEST_FRAME_EXTENTS {
            conn.change_property32(window, a._NET_FRAME_EXTENTS, atom::CARDINAL, &[0, 0, 0, 0]);
        } else if let Some(w) = self.windows.get(&window) {
            if kind == a._NET_WM_STATE {
                let set = |now: bool| match d[0] {
                    0 => Some(false),
                    1 => Some(true),
                    2 => Some(!now),
                    _ => None,
                };
                let has = |x: u32| d[1] == x || d[2] == x;
                if has(a._NET_WM_STATE_FULLSCREEN) {
                    if let Some(on) = set(w.fullscreen) {
                        out.push(WmEvent::Fullscreen { window, on });
                    }
                }
                if has(a._NET_WM_STATE_MAXIMIZED_VERT) || has(a._NET_WM_STATE_MAXIMIZED_HORZ) {
                    if let Some(on) = set(w.maximized) {
                        out.push(WmEvent::Maximize { window, on });
                    }
                }
            } else if kind == a._NET_ACTIVE_WINDOW {
                out.push(WmEvent::Activate { window });
            } else if kind == a.WM_CHANGE_STATE {
                if d[0] == 3 {
                    out.push(WmEvent::Minimize { window });
                }
            } else if kind == a._NET_WM_MOVERESIZE {
                match d[2] {
                    e @ 0..=7 => out.push(WmEvent::MoveResize { window, edge: Some(e) }),
                    8 | 10 => out.push(WmEvent::MoveResize { window, edge: None }),
                    9 => out.push(WmEvent::MoveResize { window, edge: Some(4) }),
                    11 => out.push(WmEvent::MoveResizeCancel { window }),
                    _ => {}
                }
            }
        }
    }

    // ----- what the compositor asks -----

    /// Places a window (the compositor moved or resized it): ConfigureWindow, and for a
    /// managed window the synthetic ConfigureNotify of ICCCM 4.1.5.
    pub fn configure(&mut self, conn: &mut Conn, window: u32, x: i16, y: i16, w: u16, h: u16) {
        let (w, h) = (w.max(1), h.max(1));
        conn.configure_window(
            window,
            &[(config::X, x as i32 as u32), (config::Y, y as i32 as u32), (config::WIDTH, u32::from(w)), (config::HEIGHT, u32::from(h)), (config::BORDER_WIDTH, 0)],
        );
        let managed = match self.windows.get_mut(&window) {
            Some(win) => {
                (win.x, win.y, win.w, win.h) = (x, y, w, h);
                !win.or
            }
            None => false,
        };
        if managed {
            conn.send_event(false, window, mask::STRUCTURE_NOTIFY, &crate::proto::configure_notify(window, x, y, w, h, 0));
        }
    }

    /// Gives a window the keyboard (ICCCM 4.1.7): SetInputFocus unless its WM_HINTS say
    /// input=false, and WM_TAKE_FOCUS when its WM_PROTOCOLS ask for it; `_NET_ACTIVE_WINDOW`
    /// on the root and `_NET_WM_STATE_FOCUSED` follow. None: focus to None.
    pub fn focus(&mut self, conn: &mut Conn, window: Option<u32>) {
        let old = self.focused;
        match window {
            Some(win) => {
                let (input, take) = self.windows.get(&win).map_or((true, false), |w| (w.input, w.take_focus));
                if input {
                    conn.set_input_focus(crate::proto::REVERT_POINTER_ROOT, win, 0);
                }
                if take {
                    let ev = crate::proto::client_message(win, self.atoms.WM_PROTOCOLS, [self.atoms.WM_TAKE_FOCUS, self.time, 0, 0, 0]);
                    conn.send_event(false, win, 0, &ev);
                }
            }
            None => {
                conn.set_input_focus(crate::proto::REVERT_NONE, 0, 0);
            }
        }
        conn.change_property32(self.root, self.atoms._NET_ACTIVE_WINDOW, atom::WINDOW, &[window.unwrap_or(0)]);
        self.focused = window.filter(|w| self.windows.contains_key(w));
        if old != self.focused {
            for (w, on) in [(old, false), (self.focused, true)] {
                let Some(w) = w else { continue };
                let Some(rec) = self.windows.get_mut(&w) else { continue };
                rec.focused = on;
                if rec.managed {
                    self.write_state(conn, w);
                }
            }
        }
    }

    /// Stacks a window above the others (ConfigureWindow stack-mode Above).
    pub fn raise(&mut self, conn: &mut Conn, window: u32) {
        conn.configure_window(window, &[(config::STACK_MODE, config::ABOVE)]);
        let s = self.next_stamp();
        if let Some(w) = self.windows.get_mut(&window) {
            w.stack_stamp = s;
            if w.managed {
                self.list_dirty = true;
            }
        }
    }

    /// Asks a window to close: WM_DELETE_WINDOW when its WM_PROTOCOLS has it, else
    /// KillClient (the client's connection closes).
    pub fn close(&mut self, conn: &mut Conn, window: u32) {
        let polite = self.windows.get(&window).is_some_and(|w| w.delete_window);
        if polite {
            let ev = crate::proto::client_message(window, self.atoms.WM_PROTOCOLS, [self.atoms.WM_DELETE_WINDOW, self.time, 0, 0, 0]);
            conn.send_event(false, window, 0, &ev);
        } else {
            conn.kill_client(window);
        }
    }

    /// The state the compositor gave a window: `_NET_WM_STATE` (FULLSCREEN, MAXIMIZED_VERT and
    /// _HORZ, HIDDEN, FOCUSED and the client's other states) and WM_STATE (Iconic when
    /// minimized, else Normal).
    pub fn set_state(&mut self, conn: &mut Conn, window: u32, fullscreen: bool, maximized: bool, minimized: bool) {
        let Some(w) = self.windows.get_mut(&window) else { return };
        w.fullscreen = fullscreen;
        w.maximized = maximized;
        w.minimized = minimized;
        w.asked_fullscreen = fullscreen;
        w.asked_maximized = maximized;
        let managed = w.managed;
        self.write_state(conn, window);
        if managed {
            conn.change_property32(window, self.atoms.WM_STATE, self.atoms.WM_STATE, &[if minimized { 3 } else { 1 }, 0]);
        }
    }

    fn write_state(&mut self, conn: &mut Conn, window: u32) {
        let Some(w) = self.windows.get(&window) else { return };
        let a = &self.atoms;
        let mut s = Vec::with_capacity(5 + w.extra_states.len());
        if w.fullscreen {
            s.push(a._NET_WM_STATE_FULLSCREEN);
        }
        if w.maximized {
            s.push(a._NET_WM_STATE_MAXIMIZED_VERT);
            s.push(a._NET_WM_STATE_MAXIMIZED_HORZ);
        }
        if w.minimized {
            s.push(a._NET_WM_STATE_HIDDEN);
        }
        if w.focused {
            s.push(a._NET_WM_STATE_FOCUSED);
        }
        s.extend_from_slice(&w.extra_states);
        conn.change_property32(window, a._NET_WM_STATE, atom::ATOM, &s);
    }

    /// Writes `_NET_CLIENT_LIST` (managed windows, oldest first) and
    /// `_NET_CLIENT_LIST_STACKING` (bottom to top) on the root, when they changed since the
    /// last call. Call it once after handling a batch of events: it sorts every window, so it
    /// is not done per event.
    pub fn client_list(&mut self, conn: &mut Conn) {
        if !self.list_dirty {
            return;
        }
        self.list_dirty = false;
        let mut v: Vec<(u64, u64, u32)> = self.windows.iter().filter(|(_, w)| w.managed).map(|(&id, w)| (w.manage_stamp, w.stack_stamp, id)).collect();
        v.sort_unstable_by_key(|e| e.0);
        let list: Vec<u32> = v.iter().map(|e| e.2).collect();
        conn.change_property32(self.root, self.atoms._NET_CLIENT_LIST, atom::WINDOW, &list);
        v.sort_unstable_by_key(|e| e.1);
        let list: Vec<u32> = v.iter().map(|e| e.2).collect();
        conn.change_property32(self.root, self.atoms._NET_CLIENT_LIST_STACKING, atom::WINDOW, &list);
    }
}

fn update_kind(window: u32, w: &mut Win, out: &mut Vec<WmEvent>) {
    let kind = w.net_type.unwrap_or(if w.transient.is_some() && !w.or { WindowKind::Dialog } else { WindowKind::Normal });
    let before = w.kind_sent.unwrap_or(WindowKind::Normal);
    if kind != before {
        w.kind_sent = Some(kind);
        out.push(WmEvent::Kind { window, kind });
    }
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// Control characters (C0, DEL, C1) left out, cut at `max` characters.
pub fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// A text property: UTF8_STRING as UTF-8 (bad bytes replaced), COMPOUND_TEXT as Latin-1 with
/// its ISO 2022 escape sequences left out, anything else (STRING) as Latin-1; cut at the first
/// NUL. None when there is no such property.
pub(crate) fn text(v: &Property, utf8: u32, compound: u32, max: usize) -> Option<String> {
    if v.kind == 0 || v.format != 8 {
        return None;
    }
    let b = v.value.split(|&c| c == 0).next().unwrap_or(&[]);
    let s = if v.kind == utf8 {
        String::from_utf8_lossy(b).into_owned()
    } else if v.kind == compound {
        let mut s = String::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == 0x1b {
                // ESC, intermediate bytes 0x20-0x2F, one final byte 0x30-0x7E.
                i += 1;
                while i < b.len() && (0x20..=0x2f).contains(&b[i]) {
                    i += 1;
                }
                i += 1;
            } else {
                s.push(b[i] as char);
                i += 1;
            }
        }
        s
    } else {
        latin1(b)
    };
    Some(clean(&s, max))
}
