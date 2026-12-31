//! Tests: the encoding byte for byte against Appendix B, the setup reply, every core event,
//! and the window manager driven by the fake server (`fake.rs`).

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::time::Instant;

use crate::conn::{Conn, Error, Event};
use crate::fake::*;
use crate::proto::{self, atom, config, cw, mask, op, Reply, XEvent};
use crate::wm::{WindowKind, Wm, WmEvent};

const W: u32 = 0x0020_0001;

// ---------------------------------------------------------------------------------------------
// Requests, byte for byte

fn enc(f: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut b = Vec::new();
    f(&mut b);
    assert_eq!(b.len() % 4, 0, "a request is whole 4-byte units");
    assert_eq!(proto::get16(&b, 2) as usize * 4, b.len().max(4), "the length field");
    b
}

#[test]
fn setup_request_bytes() {
    let mut b = Vec::new();
    proto::setup_request(&mut b);
    assert_eq!(b, [0x6c, 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn create_window_bytes() {
    let b = enc(|b| proto::create_window(b, 0, 0x0040_0001, 0x100, -100, -100, 1, 1, 0, 2, 0, &[(cw::OVERRIDE_REDIRECT, 1)]));
    #[rustfmt::skip]
    let want = [
        1, 0, 9, 0,
        0x01, 0x00, 0x40, 0x00,
        0x00, 0x01, 0x00, 0x00,
        0x9c, 0xff, 0x9c, 0xff,
        1, 0, 1, 0,
        0, 0, 2, 0,
        0, 0, 0, 0,
        0x00, 0x02, 0x00, 0x00,
        1, 0, 0, 0,
    ];
    assert_eq!(b, want);
}

#[test]
fn change_window_attributes_bytes_sorted_by_bit() {
    let b = enc(|b| proto::change_window_attributes(b, 0x100, &[(cw::EVENT_MASK, 0x0058_0000), (cw::BACK_PIXEL, 7)]));
    #[rustfmt::skip]
    let want = [
        2, 0, 5, 0,
        0x00, 0x01, 0x00, 0x00,
        0x02, 0x08, 0x00, 0x00,
        7, 0, 0, 0,
        0x00, 0x00, 0x58, 0x00,
    ];
    assert_eq!(b, want);
    assert_eq!(mask::SUBSTRUCTURE_REDIRECT | mask::SUBSTRUCTURE_NOTIFY | mask::PROPERTY_CHANGE, 0x0058_0000);
}

#[test]
fn one_resource_requests_bytes() {
    for (opc, id) in [(op::GET_WINDOW_ATTRIBUTES, W), (op::MAP_WINDOW, W), (op::UNMAP_WINDOW, W), (op::GET_GEOMETRY, W), (op::QUERY_TREE, 0x100), (op::KILL_CLIENT, W), (op::DESTROY_WINDOW, W)] {
        let b = enc(|b| proto::one_resource(b, opc, id));
        let mut want = vec![opc, 0, 2, 0];
        want.extend_from_slice(&id.to_le_bytes());
        assert_eq!(b, want);
    }
    assert_eq!((op::GET_WINDOW_ATTRIBUTES, op::MAP_WINDOW, op::GET_GEOMETRY, op::QUERY_TREE, op::KILL_CLIENT), (3, 8, 14, 15, 113));
}

#[test]
fn configure_window_bytes() {
    let b = enc(|b| proto::configure_window(b, W, &[(config::STACK_MODE, config::ABOVE), (config::WIDTH, 640), (config::X, -5i32 as u32)]));
    #[rustfmt::skip]
    let want = [
        12, 0, 6, 0,
        0x01, 0x00, 0x20, 0x00,
        0x45, 0x00, 0, 0,
        0xfb, 0xff, 0xff, 0xff,
        0x80, 0x02, 0, 0,
        0, 0, 0, 0,
    ];
    assert_eq!(b, want);
}

#[test]
fn intern_atom_bytes_padded() {
    let b = enc(|b| proto::intern_atom(b, false, b"WM_STATE"));
    assert_eq!(b, [16, 0, 4, 0, 8, 0, 0, 0, b'W', b'M', b'_', b'S', b'T', b'A', b'T', b'E']);
    let b = enc(|b| proto::intern_atom(b, true, b"UTF8_STRING"));
    let mut want = vec![16, 1, 5, 0, 11, 0, 0, 0];
    want.extend_from_slice(b"UTF8_STRING\0");
    assert_eq!(b, want);
    // A name longer than any of ours is cut, never a length past 16 bits.
    let long = vec![b'A'; 70_000];
    let b = enc(|b| proto::intern_atom(b, false, &long));
    assert_eq!(proto::get16(&b, 4) as usize, proto::MAX_ATOM_NAME);
}

#[test]
fn change_property_bytes() {
    let b = enc(|b| proto::change_property(b, 0, W, atom::WM_NAME, atom::STRING, 8, b"abcde"));
    #[rustfmt::skip]
    let want = [
        18, 0, 8, 0,
        0x01, 0x00, 0x20, 0x00,
        39, 0, 0, 0,
        31, 0, 0, 0,
        8, 0, 0, 0,
        5, 0, 0, 0,
        b'a', b'b', b'c', b'd', b'e', 0, 0, 0,
    ];
    assert_eq!(b, want);
    let b = enc(|b| proto::change_property(b, 0, W, 300, atom::CARDINAL, 32, &[1, 0, 0, 0, 2, 0, 0, 0, 9]));
    // The stray ninth byte is not a whole CARD32 and is left out.
    assert_eq!(&b[16..24], &[32, 0, 0, 0, 2, 0, 0, 0]);
    assert_eq!(&b[24..], &[1, 0, 0, 0, 2, 0, 0, 0]);
}

#[test]
fn small_requests_bytes() {
    let w = W.to_le_bytes();
    let cat = |parts: &[&[u8]]| parts.concat();
    assert_eq!(enc(|b| proto::delete_property(b, W, 39)), cat(&[&[19, 0, 3, 0], &w, &[39, 0, 0, 0]]));
    assert_eq!(
        enc(|b| proto::get_property(b, false, W, 39, 0, 0, 16384)),
        cat(&[&[20, 0, 6, 0], &w, &[39, 0, 0, 0], &[0; 4], &[0; 4], &[0, 0x40, 0, 0]])
    );
    assert_eq!(enc(|b| proto::set_input_focus(b, proto::REVERT_POINTER_ROOT, W, 0)), cat(&[&[42, 1, 3, 0], &w, &[0; 4]]));
    assert_eq!(enc(|b| proto::set_selection_owner(b, W, 100, 0)), cat(&[&[22, 0, 4, 0], &w, &[100, 0, 0, 0], &[0; 4]]));
    assert_eq!(enc(proto::get_input_focus), [43, 0, 1, 0]);
    let ev = proto::client_message(W, 0x65, [1, 2, 3, 4, 5]);
    assert_eq!(enc(|b| proto::send_event(b, false, W, mask::STRUCTURE_NOTIFY, &ev)), cat(&[&[25, 0, 11, 0], &w, &[0, 0, 2, 0], &ev]));
}

#[test]
fn event_encoders_bytes() {
    let w = W.to_le_bytes();
    let ev = proto::client_message(W, 0x65, [1, 2, 3, 4, 5]);
    let mut want = vec![33, 32, 0, 0];
    want.extend_from_slice(&w);
    want.extend_from_slice(&[0x65, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 5, 0, 0, 0]);
    assert_eq!(ev.to_vec(), want);
    let ev = proto::configure_notify(W, 10, -20, 300, 200, 0);
    let mut want = vec![22, 0, 0, 0];
    want.extend_from_slice(&w);
    want.extend_from_slice(&w);
    want.extend_from_slice(&[0, 0, 0, 0, 10, 0, 0xec, 0xff, 0x2c, 0x01, 0xc8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(ev.to_vec(), want);
    // What we encode, the parser reads back.
    assert_eq!(
        proto::parse_event(&ev),
        XEvent::ConfigureNotify { event: W, window: W, above: 0, x: 10, y: -20, w: 300, h: 200, border: 0, override_redirect: false }
    );
}

// ---------------------------------------------------------------------------------------------
// The setup reply

#[test]
fn setup_reply_parsed() {
    let b = setup_reply(ROOT, 65535);
    let head: [u8; 8] = b[..8].try_into().unwrap();
    assert_eq!(proto::setup_reply_len(&head), b.len());
    let Some(proto::SetupReply::Success(s)) = proto::parse_setup_reply(&b) else { panic!() };
    assert_eq!((s.protocol_major, s.protocol_minor), (11, 0));
    assert_eq!(s.vendor, "Phai test");
    assert_eq!((s.resource_id_base, s.resource_id_mask), (ID_BASE, ID_MASK));
    assert_eq!(s.max_request_length, 65535);
    assert_eq!((s.root, s.root_depth, s.root_visual), (ROOT, 24, 0x21));
    assert_eq!((s.width, s.height, s.width_mm, s.height_mm), (1920, 1080, 508, 285));
    assert_eq!((s.min_keycode, s.max_keycode, s.screens), (8, 255, 1));
    // Every cut of it is refused, none panics.
    for n in 0..b.len() {
        assert_eq!(proto::parse_setup_reply(&b[..n]), None, "cut at {n}");
    }
}

#[test]
fn setup_refused() {
    let reason = b"No protocol specified";
    let mut b = vec![0, reason.len() as u8, 11, 0, 0, 0, 6, 0];
    b.extend_from_slice(reason);
    b.extend_from_slice(&[0, 0, 0]);
    assert_eq!(proto::parse_setup_reply(&b), Some(proto::SetupReply::Refused("No protocol specified".into())));
    let r = Conn::setup(Script::new(&b, true));
    assert!(matches!(r, Err(Error::Refused(ref s)) if s == "No protocol specified"), "{:?}", r.err());
    // Closed during the setup.
    assert!(matches!(Conn::setup(Script::new(&b[..5], true)), Err(Error::Closed)));
}

#[test]
fn new_ids_from_base_and_mask() {
    let mut c = Conn::setup(Script::new(&setup_reply(ROOT, 65535), false)).unwrap();
    assert_eq!(c.new_id(), Some(ID_BASE | 1));
    assert_eq!(c.new_id(), Some(ID_BASE | 2));
    assert_eq!(c.root(), ROOT);
}

// ---------------------------------------------------------------------------------------------
// A scripted stream: the server's bytes given in advance, what we write thrown away.

struct Script {
    data: VecDeque<u8>,
    eof: bool,
}

impl Script {
    fn new(b: &[u8], eof: bool) -> Script {
        Script { data: b.iter().copied().collect(), eof }
    }
}

impl Read for Script {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.data.is_empty() {
            return if self.eof { Ok(0) } else { Err(io::ErrorKind::WouldBlock.into()) };
        }
        let n = buf.len().min(self.data.len()).min(7); // odd chunks: messages cut anywhere
        for (i, b) in self.data.drain(..n).enumerate() {
            buf[i] = b;
        }
        Ok(n)
    }
}

impl Write for Script {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn scripted(after_setup: &[u8], eof: bool) -> Conn {
    let mut b = setup_reply(ROOT, 65535);
    b.extend_from_slice(after_setup);
    Conn::setup(Script::new(&b, eof)).unwrap()
}

fn read_all(c: &mut Conn) -> Result<Vec<Event>, Error> {
    let mut all = Vec::new();
    loop {
        let v = c.read_events()?;
        if v.is_empty() {
            return Ok(all);
        }
        all.extend(v);
    }
}

#[test]
fn all_33_core_events_parsed_with_sequence() {
    let mut bytes = Vec::new();
    for code in 2u8..=34 {
        let mut e = [0u8; 32];
        e[0] = code;
        e[1] = 0x5a;
        // seq 0 (no request yet) except KeymapNotify, whose bytes 1.. are keys
        for (i, b) in e.iter_mut().enumerate().skip(4) {
            *b = i as u8;
        }
        bytes.extend_from_slice(&e);
    }
    let mut sent = [0u8; 32];
    sent[0] = proto::code::MAP_REQUEST | 0x80;
    bytes.extend_from_slice(&sent);
    let mut c = scripted(&bytes, false);
    let evs = read_all(&mut c).unwrap();
    assert_eq!(evs.len(), 34);
    for (i, e) in evs.iter().enumerate() {
        let Event::X { seq, sent, ev } = e else { panic!("{e:?}") };
        assert_eq!(*seq, 0);
        assert_eq!(*sent, i == 33);
        let code = if i == 33 { proto::code::MAP_REQUEST } else { 2 + i as u8 };
        match (code, ev) {
            (9, XEvent::FocusIn { .. }) | (10, XEvent::FocusOut { .. }) => {}
            (16, XEvent::CreateNotify { .. }) | (17, XEvent::DestroyNotify { .. }) | (18, XEvent::UnmapNotify { .. }) => {}
            (19, XEvent::MapNotify { .. }) | (20, XEvent::MapRequest { .. }) | (21, XEvent::ReparentNotify { .. }) => {}
            (22, XEvent::ConfigureNotify { .. }) | (23, XEvent::ConfigureRequest { .. }) | (28, XEvent::PropertyNotify { .. }) => {}
            (29, XEvent::SelectionClear { .. }) | (30, XEvent::SelectionRequest { .. }) | (31, XEvent::SelectionNotify { .. }) => {}
            (33, XEvent::ClientMessage { .. }) => {}
            (c, XEvent::Other { code, raw }) => {
                assert_eq!(c, *code);
                assert_eq!(raw[0], c);
            }
            (c, other) => panic!("code {c} parsed as {other:?}"),
        }
    }
    // The fields of the ones the window manager reads, at their offsets.
    let Event::X { ev: XEvent::CreateNotify { parent, window, x, y, w, h, border, override_redirect }, .. } = &evs[14] else { panic!() };
    assert_eq!((*parent, *window), (0x0706_0504, 0x0b0a_0908));
    assert_eq!((*x, *y, *w, *h, *border, *override_redirect), (0x0d0c, 0x0f0e, 0x1110, 0x1312, 0x1514, true));
    let Event::X { ev: XEvent::ConfigureRequest { stack_mode, mask, sibling, .. }, .. } = &evs[21] else { panic!() };
    assert_eq!((*stack_mode, *mask, *sibling), (0x5a, 0x1b1a, 0x0f0e_0d0c));
    let Event::X { ev: XEvent::ClientMessage { format, kind, data, .. }, .. } = &evs[31] else { panic!() };
    assert_eq!((*format, *kind, data[0]), (0x5a, 0x0b0a_0908, 12));
}

#[test]
fn generic_event_read_whole() {
    let mut e = vec![35u8, 7, 0, 0, 2, 0, 0, 0, 9, 0];
    e.resize(40, 0xaa);
    let mut c = scripted(&e, false);
    let evs = read_all(&mut c).unwrap();
    assert!(matches!(&evs[..], [Event::X { ev: XEvent::Generic { extension: 7, evtype: 9, data }, .. }] if data.len() == 8));
}

// ---------------------------------------------------------------------------------------------
// Garbage, cut and closed streams

#[test]
fn reply_nobody_asked_for_is_a_protocol_error() {
    let mut r = [0u8; 32];
    r[0] = 1;
    let mut c = scripted(&r, false);
    assert!(matches!(c.read_events(), Err(Error::Protocol(_))));
    // Dead afterwards, and says so.
    assert!(matches!(c.read_events(), Err(Error::Closed)));
}

#[test]
fn sequence_from_the_future_is_a_protocol_error() {
    let mut e = [0u8; 32];
    e[0] = proto::code::MAP_REQUEST;
    e[2] = 5;
    let mut c = scripted(&e, false);
    assert!(matches!(c.read_events(), Err(Error::Protocol(_))));
}

#[test]
fn huge_length_is_refused_without_allocating() {
    let mut r = [0u8; 32];
    r[0] = 1;
    r[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut c = scripted(&r, false);
    c.get_input_focus();
    assert!(matches!(c.read_events(), Err(Error::Protocol(_))));
}

#[test]
fn cut_message_waits_then_closed() {
    let mut e = [0u8; 32];
    e[0] = proto::code::MAP_REQUEST;
    let mut bytes = e.to_vec();
    bytes.extend_from_slice(&e[..20]);
    let mut c = scripted(&bytes, true);
    // The whole event first, then the close; the cut one is never an event.
    assert_eq!(c.read_events().unwrap().len(), 1);
    assert!(matches!(c.read_events(), Err(Error::Closed)));
    assert!(c.flush().is_err());
}

#[test]
fn replies_out_of_order_are_a_protocol_error() {
    // Two GetInputFocus waiting (1 and 2); the server answers 2 first.
    let mut r = [0u8; 32];
    r[0] = 1;
    r[2] = 2;
    let mut c = scripted(&r, false);
    c.get_input_focus();
    c.get_input_focus();
    assert!(matches!(c.read_events(), Err(Error::Protocol(_))));
}

/// A small generator so the fuzz tests repeat exactly.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }
}

#[test]
fn garbage_streams_never_panic() {
    let mut rng = Lcg(7);
    for round in 0..300 {
        let n = (rng.next() % 4000) as usize;
        let mut bytes: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        // Half the rounds look more like X: codes a real server sends.
        if round % 2 == 0 {
            for m in bytes.chunks_mut(32) {
                m[0] = [0, 1, 16, 17, 19, 20, 22, 23, 28, 33, 35][(rng.next() % 11) as usize];
            }
        }
        let mut c = scripted(&bytes, round % 3 == 0);
        for _ in 0..(rng.next() % 5) {
            c.get_property(W, 39, 0, 0, 16);
        }
        for _ in 0..10_000 {
            match c.read_events() {
                Ok(v) if v.is_empty() => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The window manager on the fake server

struct T {
    fake: crate::fake::Shared<Fake>,
    conn: Conn,
    wm: Wm,
}

fn start(prep: impl FnOnce(&mut Fake)) -> T {
    let fake = Fake::new();
    prep(&mut fake.borrow_mut());
    let mut conn = Conn::setup(FakeStream(fake.clone())).unwrap();
    let wm = Wm::new(&mut conn).unwrap();
    T { fake, conn, wm }
}

impl T {
    fn ev(&self, e: [u8; 32]) {
        self.fake.borrow_mut().event(e);
    }
    fn atom(&self, name: &str) -> u32 {
        self.fake.borrow_mut().atom(name)
    }
    /// Flushes, reads and handles until both sides are quiet.
    fn pump(&mut self) -> Vec<WmEvent> {
        let mut all = Vec::new();
        for _ in 0..1_000_000 {
            self.conn.flush().unwrap();
            let evs = self.conn.read_events().unwrap();
            if evs.is_empty() {
                self.wm.client_list(&mut self.conn);
                self.conn.flush().unwrap();
                if !self.conn.wants_write() && self.fake.borrow().out.is_empty() {
                    return all;
                }
                continue;
            }
            for e in &evs {
                all.extend(self.wm.handle(&mut self.conn, e));
            }
        }
        panic!("never quiet");
    }
    fn prop32(&self, window: u32, name: &str) -> Option<Vec<u32>> {
        let a = self.atom(name);
        self.fake.borrow().prop32(window, a)
    }
    fn count(&self, opcode: u8) -> usize {
        self.fake.borrow().logged(opcode).len()
    }
    fn x(&self, ev: XEvent) -> Event {
        Event::X { seq: self.conn.last_sent(), sent: false, ev }
    }
}

#[test]
fn wm_starts_and_says_who_it_is() {
    let mut t = start(|_| {});
    t.pump();
    let check = t.wm.check_window();
    assert_eq!(check, ID_BASE | 1);
    assert_eq!(t.prop32(ROOT, "_NET_SUPPORTING_WM_CHECK"), Some(vec![check]));
    assert_eq!(t.prop32(check, "_NET_SUPPORTING_WM_CHECK"), Some(vec![check]));
    let name = t.atom("_NET_WM_NAME");
    assert_eq!(t.fake.borrow().props.get(&(check, name)).map(|p| p.2.clone()), Some(b"phai-display".to_vec()));
    let supported = t.prop32(ROOT, "_NET_SUPPORTED").unwrap();
    for n in ["_NET_WM_STATE_FULLSCREEN", "_NET_ACTIVE_WINDOW", "_NET_CLIENT_LIST", "_NET_WM_MOVERESIZE", "_NET_WM_WINDOW_TYPE_DIALOG"] {
        assert!(supported.contains(&t.atom(n)), "{n}");
    }
    // The root's events: SubstructureRedirect | SubstructureNotify | PropertyChange, and nothing else.
    let cwa = t.fake.borrow().logged(op::CHANGE_WINDOW_ATTRIBUTES)[0].clone();
    assert_eq!(proto::get32(&cwa, 4), ROOT);
    assert_eq!(proto::get32(&cwa, 12), 0x0058_0000);
    assert_eq!(t.wm.atoms().WL_SURFACE_ID, t.atom("WL_SURFACE_ID"));
    // Xwayland's rootless mode gives X windows their wl_surfaces only once the window manager has
    // redirected the root's children, by hand (seen on Xwayland 24.1 on Phai OS, 2026-12-12)
    assert_eq!(t.fake.borrow().redirected, vec![(ROOT, proto::composite::MANUAL)]);
}

#[test]
fn x_resource_counts_the_clients() {
    let mut t = start(|f| f.clients = 3);
    t.pump();
    let op = t.wm.xres_opcode().expect("the fake server has X-Resource");
    let seq = t.conn.xres_query_clients(op);
    let _ = t.conn.flush();
    let evs = t.conn.roundtrip(seq).unwrap();
    let want = vec![0, 1 << 21, 2 << 21];
    assert!(evs.iter().any(|e| matches!(e, Event::Reply { seq: s, reply: Reply::Clients { bases } } if *s == seq && *bases == want)), "{evs:?}");
}

#[test]
fn an_x_server_without_composite_is_managed_all_the_same() {
    let mut t = start(|f| f.no_composite = true);
    t.pump();
    assert!(t.fake.borrow().redirected.is_empty());
    assert_eq!(t.prop32(ROOT, "_NET_SUPPORTING_WM_CHECK"), Some(vec![t.wm.check_window()]));
}

#[test]
fn another_wm_is_an_error() {
    let fake = Fake::new();
    fake.borrow_mut().other_wm = true;
    let mut conn = Conn::setup(FakeStream(fake.clone())).unwrap();
    assert!(matches!(Wm::new(&mut conn), Err(Error::OtherWm)));
}

#[test]
fn normal_window_mapped_with_title_class_and_protocols() {
    let mut t = start(|_| {});
    t.ev(ev_create_notify(W, 10, 20, 640, 480, false));
    assert_eq!(t.pump(), vec![WmEvent::New { window: W, override_redirect: false, x: 10, y: 20, w: 640, h: 480 }]);
    let (net_name, utf8, protocols, delete, pid) = (t.atom("_NET_WM_NAME"), t.atom("UTF8_STRING"), t.atom("WM_PROTOCOLS"), t.atom("WM_DELETE_WINDOW"), t.atom("_NET_WM_PID"));
    {
        let mut f = t.fake.borrow_mut();
        f.set_prop(W, net_name, utf8, 8, "สวัสดี ไผ่".as_bytes());
        f.set_prop(W, atom::WM_NAME, atom::STRING, 8, b"hello");
        f.set_prop(W, atom::WM_CLASS, atom::STRING, 8, b"gedit\0Gedit\0");
        f.set_prop32(W, protocols, atom::ATOM, &[delete]);
        f.set_prop32(W, pid, atom::CARDINAL, &[4242]);
    }
    for a in [net_name, atom::WM_NAME, atom::WM_CLASS, protocols, pid] {
        t.ev(ev_property_notify(W, a));
    }
    t.ev(ev_map_request(W));
    let e = t.pump();
    assert_eq!(
        e,
        vec![
            WmEvent::Title { window: W, title: "สวัสดี ไผ่".into() },
            WmEvent::Class { window: W, instance: "gedit".into(), class: "Gedit".into() },
            WmEvent::Pid { window: W, pid: 4242 },
            WmEvent::Map { window: W },
        ]
    );
    assert_eq!(t.count(op::MAP_WINDOW), 1);
    assert_eq!(t.prop32(W, "WM_STATE"), Some(vec![1, 0]));
    assert_eq!(t.prop32(W, "_NET_FRAME_EXTENTS"), Some(vec![0, 0, 0, 0]));
    assert!(t.wm.is_managed(W));
    assert_eq!(t.prop32(ROOT, "_NET_CLIENT_LIST"), Some(vec![W]));
    assert_eq!(t.prop32(ROOT, "_NET_CLIENT_LIST_STACKING"), Some(vec![W]));

    // The compositor places it; the client hears where it is (ICCCM 4.1.5).
    t.wm.configure(&mut t.conn, W, 100, 50, 800, 600);
    t.pump();
    let cfg = t.fake.borrow().logged(op::CONFIGURE_WINDOW).last().unwrap().to_vec();
    assert_eq!(proto::get16(&cfg, 8), config::X | config::Y | config::WIDTH | config::HEIGHT | config::BORDER_WIDTH);
    let sent = t.fake.borrow().logged(op::SEND_EVENT).last().unwrap().to_vec();
    assert_eq!(&sent[12..44], &proto::configure_notify(W, 100, 50, 800, 600, 0));

    // A ConfigureRequest of a mapped managed window: the size as asked, the position ours.
    t.ev(ev_configure_request(W, 0, 0, 1024, 768, config::X | config::Y | config::WIDTH | config::HEIGHT));
    assert_eq!(t.pump(), vec![WmEvent::Configure { window: W, x: 100, y: 50, w: 1024, h: 768 }]);
    let sent = t.fake.borrow().logged(op::SEND_EVENT).last().unwrap().to_vec();
    assert_eq!(&sent[12..44], &proto::configure_notify(W, 100, 50, 1024, 768, 0));

    // Focus: SetInputFocus, _NET_ACTIVE_WINDOW, _NET_WM_STATE_FOCUSED.
    t.wm.focus(&mut t.conn, Some(W));
    t.pump();
    let f = t.fake.borrow().logged(op::SET_INPUT_FOCUS).last().unwrap().to_vec();
    assert_eq!(proto::get32(&f, 4), W);
    assert_eq!(t.prop32(ROOT, "_NET_ACTIVE_WINDOW"), Some(vec![W]));
    assert_eq!(t.prop32(W, "_NET_WM_STATE"), Some(vec![t.atom("_NET_WM_STATE_FOCUSED")]));
    assert_eq!(t.wm.focused(), Some(W));

    // Raise.
    t.wm.raise(&mut t.conn, W);
    t.pump();
    let cfg = t.fake.borrow().logged(op::CONFIGURE_WINDOW).last().unwrap().to_vec();
    assert_eq!(proto::get16(&cfg, 8), config::STACK_MODE);

    // Close: WM_DELETE_WINDOW, as the client asked.
    t.wm.close(&mut t.conn, W);
    t.pump();
    let sent = t.fake.borrow().logged(op::SEND_EVENT).last().unwrap().to_vec();
    let XEvent::ClientMessage { window, kind, data, .. } = proto::parse_event(&sent[12..44]) else { panic!() };
    assert_eq!((window, kind, XEvent::data32(&data)[0]), (W, protocols, delete));
    assert_eq!(t.count(op::KILL_CLIENT), 0);

    // Withdrawn, then destroyed.
    t.ev(ev_unmap_notify(W));
    assert_eq!(t.pump(), vec![WmEvent::Unmap { window: W }]);
    assert_eq!(t.prop32(W, "WM_STATE"), None);
    assert_eq!(t.prop32(ROOT, "_NET_CLIENT_LIST"), Some(vec![]));
    assert_eq!(t.wm.focused(), None);
    t.ev(ev_destroy_notify(W));
    assert_eq!(t.pump(), vec![WmEvent::Destroy { window: W }]);
    assert_eq!(t.wm.window_count(), 0);
    assert_eq!(t.wm.pending_count(), 0);
}

/// A window told it fills the screen keeps that size whatever it asks (GTK 3 asked for its own back), until it does not.
#[test]
fn one_that_fills_the_screen_keeps_its_size() {
    let mut t = start(|_| {});
    t.ev(ev_create_notify(W, 0, 0, 300, 200, false));
    t.ev(ev_map_request(W));
    t.pump();
    let size = config::WIDTH | config::HEIGHT;
    for (full, max) in [(false, true), (true, false), (true, true)] {
        t.wm.set_state(&mut t.conn, W, full, max, false);
        t.wm.configure(&mut t.conn, W, 0, 28, 1366, 740);
        t.pump();
        t.ev(ev_configure_request(W, 0, 0, 1346, 749, size));
        assert_eq!(t.pump(), vec![]);
        let sent = t.fake.borrow().logged(op::SEND_EVENT).last().unwrap().to_vec();
        assert_eq!(&sent[12..44], &proto::configure_notify(W, 0, 28, 1366, 740, 0), "told the size it has");
    }
    t.wm.set_state(&mut t.conn, W, false, false, false);
    t.ev(ev_configure_request(W, 0, 0, 640, 480, size));
    assert_eq!(t.pump(), vec![WmEvent::Configure { window: W, x: 0, y: 28, w: 640, h: 480 }]);
}

/// Tk's menus: made as windows, made override-redirect after, moved, then mapped.
#[test]
fn a_menu_that_became_one_after_it_was_made() {
    let mut t = start(|_| {});
    t.ev(ev_create_notify(W, 0, 0, 1, 1, false));
    t.pump();
    t.ev(ev_configure_notify(W, 210, 95, 120, 64, true));
    assert_eq!(
        t.pump(),
        vec![WmEvent::OverrideRedirect { window: W, on: true }, WmEvent::Configure { window: W, x: 210, y: 95, w: 120, h: 64 }]
    );
    t.ev(ev_map_notify(W, true));
    assert_eq!(t.pump(), vec![WmEvent::Map { window: W }]);
    assert!(!t.wm.is_managed(W));
}

#[test]
fn close_without_wm_delete_window_kills_the_client() {
    let mut t = start(|_| {});
    t.ev(ev_create_notify(W, 0, 0, 100, 100, false));
    t.pump();
    t.wm.close(&mut t.conn, W);
    t.pump();
    assert_eq!(t.count(op::KILL_CLIENT), 1);
    assert_eq!(proto::get32(t.fake.borrow().logged(op::KILL_CLIENT)[0], 4), W);
}

#[test]
fn menu_override_redirect() {
    let mut t = start(|_| {});
    let (ty, popup) = (t.atom("_NET_WM_WINDOW_TYPE"), t.atom("_NET_WM_WINDOW_TYPE_POPUP_MENU"));
    t.fake.borrow_mut().set_prop32(W, ty, atom::ATOM, &[popup]);
    // Created and mapped in one go: Map still waits for the properties.
    t.ev(ev_create_notify(W, 300, 200, 150, 400, true));
    t.ev(ev_map_notify(W, true));
    assert_eq!(
        t.pump(),
        vec![
            WmEvent::New { window: W, override_redirect: true, x: 300, y: 200, w: 150, h: 400 },
            WmEvent::Kind { window: W, kind: WindowKind::PopupMenu },
            WmEvent::Map { window: W },
        ]
    );
    // Never managed: no WM_STATE, not in the client list, no MapWindow of ours.
    assert_eq!(t.prop32(W, "WM_STATE"), None);
    assert!(!t.wm.is_managed(W));
    assert_eq!(t.count(op::MAP_WINDOW), 0);
    t.ev(ev_configure_notify(W, 310, 210, 150, 380, true));
    assert_eq!(t.pump(), vec![WmEvent::Configure { window: W, x: 310, y: 210, w: 150, h: 380 }]);
    // Its own ConfigureRequest (it is override-redirect, but say it asked): granted as asked.
    t.ev(ev_configure_request(W, 5, 6, 70, 80, config::X | config::Y | config::WIDTH | config::HEIGHT));
    t.pump();
    let cfg = t.fake.borrow().logged(op::CONFIGURE_WINDOW).last().unwrap().to_vec();
    assert_eq!(proto::get32(&cfg, 12) as i32, 5);
    assert_eq!(proto::get32(&cfg, 20), 70);
}

#[test]
fn transient_dialog() {
    let mut t = start(|_| {});
    let (p, d) = (W, W + 1);
    t.fake.borrow_mut().set_prop32(d, atom::WM_TRANSIENT_FOR, atom::WINDOW, &[p]);
    t.ev(ev_create_notify(p, 0, 0, 800, 600, false));
    t.ev(ev_map_request(p));
    t.ev(ev_create_notify(d, 100, 100, 300, 200, false));
    t.ev(ev_map_request(d));
    let e = t.pump();
    let of_d: Vec<_> = e.into_iter().filter(|e| format!("{e:?}").contains(&format!("window: {d}"))).collect();
    assert_eq!(
        of_d,
        vec![
            WmEvent::New { window: d, override_redirect: false, x: 100, y: 100, w: 300, h: 200 },
            WmEvent::Transient { window: d, parent: Some(p) },
            WmEvent::Kind { window: d, kind: WindowKind::Dialog },
            WmEvent::Map { window: d },
        ]
    );
    // A transient for itself or the root is no parent.
    t.fake.borrow_mut().set_prop32(d, atom::WM_TRANSIENT_FOR, atom::WINDOW, &[d]);
    t.ev(ev_property_notify(d, atom::WM_TRANSIENT_FOR));
    assert_eq!(
        t.pump(),
        vec![WmEvent::Transient { window: d, parent: None }, WmEvent::Kind { window: d, kind: WindowKind::Normal }]
    );
    assert_eq!(t.prop32(ROOT, "_NET_CLIENT_LIST"), Some(vec![p, d]));
}

#[test]
fn wl_surface_id_before_and_after_map() {
    let mut t = start(|_| {});
    let sid = t.atom("WL_SURFACE_ID");
    // Before the map.
    t.ev(ev_create_notify(W, 0, 0, 100, 100, false));
    t.ev(ev_client_message(W, sid, [7, 0, 0, 0, 0]));
    t.ev(ev_map_request(W));
    let e = t.pump();
    assert_eq!(&e[1..], &[WmEvent::Surface { window: W, surface: 7 }, WmEvent::Map { window: W }]);
    assert_eq!(t.wm.surface_of(W), Some(7));
    // After the map (a second window).
    let w2 = W + 1;
    t.ev(ev_create_notify(w2, 0, 0, 100, 100, false));
    t.ev(ev_map_request(w2));
    t.pump();
    t.ev(ev_client_message(w2, sid, [8, 0, 0, 0, 0]));
    assert_eq!(t.pump(), vec![WmEvent::Surface { window: w2, surface: 8 }]);
    // Before the window is known at all: kept, and said after its New.
    let w3 = W + 2;
    t.ev(ev_client_message(w3, sid, [9, 0, 0, 0, 0]));
    assert_eq!(t.pump(), vec![]);
    t.ev(ev_create_notify(w3, 1, 2, 3, 4, true));
    assert_eq!(
        t.pump(),
        vec![WmEvent::New { window: w3, override_redirect: true, x: 1, y: 2, w: 3, h: 4 }, WmEvent::Surface { window: w3, surface: 9 }]
    );
    // WL_SURFACE_SERIAL (xwayland_shell_v1): 64 bits in two CARD32.
    let serial = t.atom("WL_SURFACE_SERIAL");
    t.ev(ev_client_message(w3, serial, [5, 1, 0, 0, 0]));
    assert_eq!(t.pump(), vec![WmEvent::SurfaceSerial { window: w3, serial: (1 << 32) | 5 }]);
    // Early ones are bounded.
    for i in 0..10_000 {
        t.ev(ev_client_message(0x0030_0000 + i, sid, [i, 0, 0, 0, 0]));
    }
    assert_eq!(t.pump(), vec![]);
}

#[test]
fn destroyed_while_property_replies_pending() {
    let mut t = start(|_| {});
    // Created: eleven property reads go out; destroyed before any reply is read.
    let evs = [t.x(XEvent::CreateNotify { parent: ROOT, window: W, x: 0, y: 0, w: 10, h: 10, border: 0, override_redirect: false })];
    let out = t.wm.handle(&mut t.conn, &evs[0]);
    assert_eq!(out.len(), 1);
    assert_eq!(t.wm.pending_count(), 11);
    let out = { let ev = t.x(XEvent::DestroyNotify { event: ROOT, window: W }); t.wm.handle(&mut t.conn, &ev) };
    assert_eq!(out, vec![WmEvent::Destroy { window: W }]);
    // The same id made again at once (ids are given again): its reads are its own.
    t.fake.borrow_mut().set_prop(W, atom::WM_NAME, atom::STRING, 8, b"second");
    let out = { let ev = t.x(XEvent::CreateNotify { parent: ROOT, window: W, x: 0, y: 0, w: 20, h: 20, border: 0, override_redirect: false }); t.wm.handle(&mut t.conn, &ev) };
    assert_eq!(out.len(), 1);
    // The replies of both come now; the first window's are dropped.
    assert_eq!(t.pump(), vec![WmEvent::Title { window: W, title: "second".into() }]);
    assert_eq!(t.wm.pending_count(), 0);

    // And with the server already knowing it is gone: errors instead of replies.
    let w2 = W + 1;
    { let ev = t.x(XEvent::CreateNotify { parent: ROOT, window: w2, x: 0, y: 0, w: 10, h: 10, border: 0, override_redirect: false }); t.wm.handle(&mut t.conn, &ev) };
    t.fake.borrow_mut().destroyed.insert(w2);
    t.ev(ev_destroy_notify(w2));
    assert_eq!(t.pump(), vec![WmEvent::Destroy { window: w2 }]);
    assert_eq!(t.wm.pending_count(), 0);
    assert_eq!(t.wm.window_count(), 1);
}

#[test]
fn property_changed_again_while_read_is_read_once_more() {
    let mut t = start(|_| {});
    t.ev(ev_create_notify(W, 0, 0, 10, 10, false));
    t.pump();
    let before = t.fake.borrow().logged(op::GET_PROPERTY).iter().filter(|r| proto::get32(r, 8) == atom::WM_NAME).count();
    t.fake.borrow_mut().set_prop(W, atom::WM_NAME, atom::STRING, 8, b"x");
    for _ in 0..50 {
        t.ev(ev_property_notify(W, atom::WM_NAME));
    }
    assert_eq!(t.pump(), vec![WmEvent::Title { window: W, title: "x".into() }]);
    let after = t.fake.borrow().logged(op::GET_PROPERTY).iter().filter(|r| proto::get32(r, 8) == atom::WM_NAME).count();
    assert_eq!(after - before, 2, "one read, and one more for the changes during it");
}

#[test]
fn titles_cleaned_and_cut() {
    let mut t = start(|_| {});
    let (net_name, utf8, compound) = (t.atom("_NET_WM_NAME"), t.atom("UTF8_STRING"), t.atom("COMPOUND_TEXT"));
    t.ev(ev_create_notify(W, 0, 0, 10, 10, false));
    t.pump();
    // WM_NAME in Latin-1.
    t.fake.borrow_mut().set_prop(W, atom::WM_NAME, atom::STRING, 8, &[b'c', b'a', b'f', 0xe9]);
    t.ev(ev_property_notify(W, atom::WM_NAME));
    assert_eq!(t.pump(), vec![WmEvent::Title { window: W, title: "café".into() }]);
    // _NET_WM_NAME wins; control characters out; bad UTF-8 replaced.
    t.fake.borrow_mut().set_prop(W, net_name, utf8, 8, b"a\x07b\nc\x1b[31m\xff");
    t.ev(ev_property_notify(W, net_name));
    assert_eq!(t.pump(), vec![WmEvent::Title { window: W, title: "abc[31m\u{fffd}".into() }]);
    // Long: cut at 512 characters (Thai letters are 3 bytes each).
    let long = "ก".repeat(5000);
    t.fake.borrow_mut().set_prop(W, net_name, utf8, 8, long.as_bytes());
    t.ev(ev_property_notify(W, net_name));
    let e = t.pump();
    let [WmEvent::Title { title, .. }] = &e[..] else { panic!("{e:?}") };
    assert_eq!(title.chars().count(), crate::wm::MAX_TITLE);
    // Deleted: WM_NAME is the title again.
    t.fake.borrow_mut().props.remove(&(W, net_name));
    t.ev(ev_property_notify(W, net_name));
    assert_eq!(t.pump(), vec![WmEvent::Title { window: W, title: "café".into() }]);
    // COMPOUND_TEXT: ISO 2022 escapes left out.
    let p = proto::Property { kind: compound, format: 8, bytes_after: 0, value: b"\x1b-Ahi\xe9\x1b%G".to_vec() };
    assert_eq!(crate::wm::text(&p, utf8, compound, 512), Some("hié".into()));
    // A name of 64 KiB is read whole; more is cut by the read itself.
    let huge = vec![b'z'; 200_000];
    t.fake.borrow_mut().set_prop(W, atom::WM_NAME, atom::STRING, 8, &huge);
    t.ev(ev_property_notify(W, atom::WM_NAME));
    t.pump();
    let r = t.fake.borrow().logged(op::GET_PROPERTY).last().unwrap().to_vec();
    assert_eq!(proto::get32(&r, 20), 16384);
}

#[test]
fn hints_types_and_states_before_map() {
    let mut t = start(|_| {});
    let (motif, st, fs, mv, mh, above) = (
        t.atom("_MOTIF_WM_HINTS"),
        t.atom("_NET_WM_STATE"),
        t.atom("_NET_WM_STATE_FULLSCREEN"),
        t.atom("_NET_WM_STATE_MAXIMIZED_VERT"),
        t.atom("_NET_WM_STATE_MAXIMIZED_HORZ"),
        t.atom("_NET_WM_STATE_ABOVE"),
    );
    {
        let mut f = t.fake.borrow_mut();
        let mut h = [0u32; 18];
        h[0] = 16 | 32;
        (h[5], h[6], h[7], h[8]) = (200, 100, 800, 600);
        f.set_prop32(W, atom::WM_NORMAL_HINTS, atom::WM_SIZE_HINTS, &h);
        f.set_prop32(W, atom::WM_HINTS, atom::WM_HINTS, &[1 | 256, 0, 0, 0, 0, 0, 0, 0, 0]);
        f.set_prop32(W, motif, motif, &[2, 0, 0, 0, 0]);
        f.set_prop32(W, st, atom::ATOM, &[fs, mv, mh, above]);
    }
    t.ev(ev_create_notify(W, 0, 0, 10, 10, false));
    t.ev(ev_map_request(W));
    let e = t.pump();
    for want in [
        WmEvent::SizeHints { window: W, min: Some((200, 100)), max: Some((800, 600)) },
        WmEvent::Urgent { window: W, on: true },
        WmEvent::Decorations { window: W, on: false },
        WmEvent::Fullscreen { window: W, on: true },
        WmEvent::Maximize { window: W, on: true },
    ] {
        assert!(e.contains(&want), "{want:?} in {e:?}");
    }
    assert_eq!(e.last(), Some(&WmEvent::Map { window: W }));
    // WM_HINTS input=false and no WM_TAKE_FOCUS: no SetInputFocus (ICCCM's No Input).
    t.wm.focus(&mut t.conn, Some(W));
    t.pump();
    assert_eq!(t.count(op::SET_INPUT_FOCUS), 0);
    // The compositor's answer: the client's other states (ABOVE) are kept.
    t.wm.set_state(&mut t.conn, W, true, false, false);
    t.pump();
    let foc = t.atom("_NET_WM_STATE_FOCUSED");
    assert_eq!(t.prop32(W, "_NET_WM_STATE"), Some(vec![fs, foc, above]));
}

#[test]
fn take_focus_protocol() {
    let mut t = start(|_| {});
    let (protocols, take) = (t.atom("WM_PROTOCOLS"), t.atom("WM_TAKE_FOCUS"));
    {
        let mut f = t.fake.borrow_mut();
        f.set_prop32(W, protocols, atom::ATOM, &[take]);
        f.set_prop32(W, atom::WM_HINTS, atom::WM_HINTS, &[1, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    t.ev(ev_create_notify(W, 0, 0, 10, 10, false));
    t.ev(ev_map_request(W));
    t.pump();
    t.wm.focus(&mut t.conn, Some(W));
    t.pump();
    // Globally Active: WM_TAKE_FOCUS only.
    assert_eq!(t.count(op::SET_INPUT_FOCUS), 0);
    let sent = t.fake.borrow().logged(op::SEND_EVENT).last().unwrap().to_vec();
    let XEvent::ClientMessage { kind, data, .. } = proto::parse_event(&sent[12..44]) else { panic!() };
    assert_eq!((kind, XEvent::data32(&data)[0]), (protocols, take));
    // Focus to none.
    t.wm.focus(&mut t.conn, None);
    t.pump();
    let f = t.fake.borrow().logged(op::SET_INPUT_FOCUS).last().unwrap().to_vec();
    assert_eq!(proto::get32(&f, 4), 0);
    assert_eq!(t.prop32(ROOT, "_NET_ACTIVE_WINDOW"), Some(vec![0]));
}

#[test]
fn client_messages() {
    let mut t = start(|_| {});
    t.ev(ev_create_notify(W, 0, 0, 10, 10, false));
    t.ev(ev_map_request(W));
    t.pump();
    let fk = t.fake.clone();
    let a = |n: &str| fk.borrow_mut().atom(n);
    let (st, fs, mv, mh) = (a("_NET_WM_STATE"), a("_NET_WM_STATE_FULLSCREEN"), a("_NET_WM_STATE_MAXIMIZED_VERT"), a("_NET_WM_STATE_MAXIMIZED_HORZ"));
    let (active, change, mr) = (a("_NET_ACTIVE_WINDOW"), a("WM_CHANGE_STATE"), a("_NET_WM_MOVERESIZE"));
    t.ev(ev_client_message(W, st, [1, fs, 0, 1, 0]));
    t.ev(ev_client_message(W, st, [2, mv, mh, 1, 0]));
    t.ev(ev_client_message(W, active, [1, 0, 0, 0, 0]));
    t.ev(ev_client_message(W, change, [3, 0, 0, 0, 0]));
    t.ev(ev_client_message(W, change, [1, 0, 0, 0, 0]));
    t.ev(ev_client_message(W, mr, [10, 10, 8, 1, 1]));
    t.ev(ev_client_message(W, mr, [10, 10, 2, 1, 1]));
    t.ev(ev_client_message(W, mr, [10, 10, 9, 1, 1]));
    t.ev(ev_client_message(W, mr, [10, 10, 11, 1, 1]));
    t.ev(ev_client_message(W, mr, [10, 10, 99, 1, 1]));
    assert_eq!(
        t.pump(),
        vec![
            WmEvent::Fullscreen { window: W, on: true },
            WmEvent::Maximize { window: W, on: true },
            WmEvent::Activate { window: W },
            WmEvent::Minimize { window: W },
            WmEvent::MoveResize { window: W, edge: None },
            WmEvent::MoveResize { window: W, edge: Some(2) },
            WmEvent::MoveResize { window: W, edge: Some(4) },
            WmEvent::MoveResizeCancel { window: W },
        ]
    );
    // The compositor grants fullscreen; a toggle then asks it off.
    t.wm.set_state(&mut t.conn, W, true, false, false);
    t.ev(ev_client_message(W, st, [2, fs, 0, 1, 0]));
    assert_eq!(t.pump(), vec![WmEvent::Fullscreen { window: W, on: false }]);
    assert_eq!(t.prop32(W, "_NET_WM_STATE"), Some(vec![fs]));
    // Minimized: Iconic and HIDDEN.
    t.wm.set_state(&mut t.conn, W, false, true, true);
    t.pump();
    assert_eq!(t.prop32(W, "WM_STATE"), Some(vec![3, 0]));
    assert_eq!(t.prop32(W, "_NET_WM_STATE"), Some(vec![mv, mh, a("_NET_WM_STATE_HIDDEN")]));
    // Our own _NET_WM_STATE writes are not read back as the client's wishes.
    assert_eq!(t.pump(), vec![]);
    // Format 8 messages and unknown windows are ignored; _NET_REQUEST_FRAME_EXTENTS answered.
    let rfe = a("_NET_REQUEST_FRAME_EXTENTS");
    t.ev(ev_client_message(0x0031_0000, rfe, [0; 5]));
    t.ev(ev_client_message(0x0031_0001, active, [0; 5]));
    assert_eq!(t.pump(), vec![]);
    assert_eq!(t.prop32(0x0031_0000, "_NET_FRAME_EXTENTS"), Some(vec![0, 0, 0, 0]));
}

#[test]
fn configure_request_of_unmapped_window_granted_as_asked() {
    let mut t = start(|_| {});
    t.ev(ev_create_notify(W, 0, 0, 10, 10, false));
    t.pump();
    t.ev(ev_configure_request(W, -30, 40, 500, 0, config::X | config::Y | config::WIDTH | config::HEIGHT));
    // A height of 0 is not a size X allows: 1.
    assert_eq!(t.pump(), vec![WmEvent::Configure { window: W, x: -30, y: 40, w: 500, h: 1 }]);
    let cfg = t.fake.borrow().logged(op::CONFIGURE_WINDOW).last().unwrap().to_vec();
    assert_eq!(proto::get32(&cfg, 12) as i32, -30);
    // Unknown window: granted too, nothing said.
    t.ev(ev_configure_request(0x0032_0000, 1, 1, 1, 1, config::WIDTH));
    assert_eq!(t.pump(), vec![]);
}

#[test]
fn adopts_windows_that_were_there_before() {
    let (a, b, c) = (W, W + 1, W + 2);
    let mut t = start(|f| {
        f.children = vec![a, b, c];
        f.windows.insert(a, (false, 2, (10, 20, 300, 200)));
        f.windows.insert(b, (true, 0, (1, 2, 3, 4)));
        f.windows.insert(c, (false, 0, (5, 5, 50, 50)));
        f.set_prop(a, atom::WM_NAME, atom::STRING, 8, b"old");
        // c was made after our selection: its CreateNotify waits already.
        f.before_tree.push(ev_create_notify(c, 5, 5, 50, 50, false));
    });
    let e = t.pump();
    assert_eq!(
        e,
        vec![
            WmEvent::New { window: c, override_redirect: false, x: 5, y: 5, w: 50, h: 50 },
            WmEvent::New { window: a, override_redirect: false, x: 10, y: 20, w: 300, h: 200 },
            WmEvent::New { window: b, override_redirect: true, x: 1, y: 2, w: 3, h: 4 },
            WmEvent::Title { window: a, title: "old".into() },
            WmEvent::Map { window: a },
        ]
    );
    assert_eq!(t.prop32(a, "WM_STATE"), Some(vec![1, 0]));
    assert_eq!(t.count(op::MAP_WINDOW), 0);
    assert_eq!(t.prop32(ROOT, "_NET_CLIENT_LIST"), Some(vec![a]));
    // A window reparented to the root is adopted; one reparented away is gone.
    let d = W + 3;
    t.fake.borrow_mut().windows.insert(d, (false, 0, (0, 0, 9, 9)));
    t.ev({
        let mut e = [0u8; 32];
        e[0] = proto::code::REPARENT_NOTIFY;
        e[4..8].copy_from_slice(&ROOT.to_le_bytes());
        e[8..12].copy_from_slice(&d.to_le_bytes());
        e[12..16].copy_from_slice(&ROOT.to_le_bytes());
        e
    });
    t.ev(ev_map_request(d));
    let e = t.pump();
    assert_eq!(e, vec![WmEvent::New { window: d, override_redirect: false, x: 0, y: 0, w: 9, h: 9 }, WmEvent::Map { window: d }]);
    t.ev({
        let mut e = [0u8; 32];
        e[0] = proto::code::REPARENT_NOTIFY;
        e[8..12].copy_from_slice(&a.to_le_bytes());
        e[12..16].copy_from_slice(&0x0050_0000u32.to_le_bytes());
        e
    });
    assert_eq!(t.pump(), vec![WmEvent::Destroy { window: a }]);
    // A child that vanished before its attributes came: forgotten quietly.
    let gone = W + 9;
    t.fake.borrow_mut().destroyed.insert(gone);
    t.ev(ev_map_request(gone));
    assert_eq!(t.pump(), vec![]);
    assert_eq!(t.wm.pending_count(), 0);
}

#[test]
fn sequence_numbers_wrap_past_16_bits() {
    let mut t = start(|f| f.log_on = false);
    t.fake.borrow_mut().set_prop(ROOT, 999, atom::STRING, 8, b"after the wrap");
    for _ in 0..70_000 {
        t.conn.delete_property(ROOT, 1000);
    }
    let s = t.conn.get_property(ROOT, 999, 0, 0, 16);
    assert!(s > 70_000);
    t.conn.flush().unwrap();
    let mut got = None;
    for _ in 0..100 {
        for e in t.conn.read_events().unwrap() {
            if let Event::Reply { seq, reply: crate::Reply::Property(p) } = e {
                got = Some((seq, p.value));
            }
        }
        if got.is_some() {
            break;
        }
    }
    assert_eq!(got, Some((s, b"after the wrap".to_vec())));
    // The connection kept itself unambiguous with its own round trips, swallowed.
    assert!(*t.fake.borrow().counts.get(&op::GET_INPUT_FOCUS).unwrap() >= 4);
    assert_eq!(t.fake.borrow().seq, s as u16);
    // An event after the wrap carries the full number; an error too.
    t.ev(ev_map_request(0x0033_0000));
    let evs = t.conn.read_events().unwrap();
    assert!(matches!(evs[..], [Event::X { seq, .. }] if seq == s));
    t.fake.borrow_mut().destroyed.insert(0x0033_0001);
    let s2 = t.conn.get_property(0x0033_0001, 999, 0, 0, 16);
    t.conn.flush().unwrap();
    let evs = t.conn.read_events().unwrap();
    assert!(matches!(evs[..], [Event::Error(e)] if e.seq == s2 && e.code == proto::err::WINDOW));
    assert_eq!(t.conn.pending_replies(), 0);
}

#[test]
fn ten_thousand_windows_created_and_destroyed() {
    let mut t = start(|f| f.log_on = false);
    let started = Instant::now();
    for i in 0..10_000u32 {
        t.ev(ev_create_notify(0x0100_0000 + i, (i % 1000) as i16, 0, 100, 100, i % 3 == 0));
        if i % 2 == 0 {
            t.ev(ev_map_request(0x0100_0000 + i));
        }
    }
    let e = t.pump();
    assert_eq!(e.iter().filter(|e| matches!(e, WmEvent::New { .. })).count(), 10_000);
    assert_eq!(e.iter().filter(|e| matches!(e, WmEvent::Map { .. })).count(), 5_000);
    assert_eq!(t.wm.window_count(), 10_000);
    assert_eq!(t.prop32(ROOT, "_NET_CLIENT_LIST").unwrap().len(), (0..10_000).filter(|i| i % 2 == 0 && i % 3 != 0).count() + (0..10_000).filter(|i| i % 6 == 0).count());
    for i in 0..10_000u32 {
        t.ev(ev_destroy_notify(0x0100_0000 + i));
    }
    let e = t.pump();
    assert_eq!(e.iter().filter(|e| matches!(e, WmEvent::Destroy { .. })).count(), 10_000);
    assert_eq!(t.wm.window_count(), 0);
    assert_eq!(t.wm.pending_count(), 0);
    assert_eq!(t.conn.pending_replies(), 0);
    let took = started.elapsed();
    assert!(took.as_secs() < 30, "took {took:?}");
    eprintln!("10,000 windows created, read, half mapped, destroyed: {took:?}");
}

#[test]
fn garbage_events_never_panic_the_wm() {
    let mut t = start(|f| f.log_on = false);
    let names = ["WL_SURFACE_ID", "_NET_WM_STATE", "_NET_ACTIVE_WINDOW", "WM_CHANGE_STATE", "_NET_WM_MOVERESIZE", "_NET_REQUEST_FRAME_EXTENTS"];
    let atoms: Vec<u32> = names.iter().map(|n| t.atom(n)).collect();
    let mut rng = Lcg(11);
    for _ in 0..20 {
        for _ in 0..500 {
            let mut e = [0u8; 32];
            for b in e.iter_mut() {
                *b = rng.next() as u8;
            }
            e[0] = 2 + (rng.next() % 33) as u8;
            // Windows from a small set, so events meet each other.
            let win = 0x0200_0000 + rng.next() % 16;
            match e[0] & 0x7f {
                16 => {
                    e[4..8].copy_from_slice(&ROOT.to_le_bytes());
                    e[8..12].copy_from_slice(&win.to_le_bytes());
                }
                33 => {
                    e[1] = 32;
                    e[4..8].copy_from_slice(&win.to_le_bytes());
                    e[8..12].copy_from_slice(&atoms[(rng.next() as usize) % atoms.len()].to_le_bytes());
                }
                17..=23 | 28 => e[8..12].copy_from_slice(&win.to_le_bytes()),
                _ => {}
            }
            t.ev(e);
        }
        t.pump();
    }
    assert!(t.wm.window_count() <= 16 + 500 * 20);
    assert_eq!(t.wm.pending_count(), 0);
}

#[test]
fn closed_connection() {
    let mut t = start(|_| {});
    t.fake.borrow_mut().closed = true;
    assert!(matches!(t.conn.read_events(), Err(Error::Closed)));
    t.conn.map_window(W);
    assert!(t.conn.flush().is_err());
}

#[test]
fn big_property_cut_to_the_request_limit() {
    let fake = Fake::new();
    fake.borrow_mut().max_request = 100; // 400 bytes
    let mut conn = Conn::setup(FakeStream(fake.clone())).unwrap();
    conn.change_property32(ROOT, 500, atom::WINDOW, &(0..1000).collect::<Vec<u32>>());
    conn.flush().unwrap();
    let f = fake.borrow();
    let r = f.logged(op::CHANGE_PROPERTY)[0];
    assert!(r.len() <= 400);
    assert_eq!(f.prop32(ROOT, 500).unwrap().len(), (400 - 24) / 4);
}

#[test]
fn grab_and_ungrab_the_server_bytes() {
    // X11 protocol: GrabServer opcode 36, UngrabServer 37, one unit long, nothing else
    let mut b = vec![];
    crate::proto::grab_server(&mut b, true);
    assert_eq!(b, [36, 0, 1, 0]);
    b.clear();
    crate::proto::grab_server(&mut b, false);
    assert_eq!(b, [37, 0, 1, 0]);
}
