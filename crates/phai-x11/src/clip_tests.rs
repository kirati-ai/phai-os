//! Tests of the clipboard bridge (`clip.rs`) on the fake server, which keeps selections as a
//! server does (`Fake::sel_sim`) and plays the other X clients: owners that answer
//! ConvertSelection (INCR too) and requestors that ask Clip and read its answers.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::clip::{self, Clip, ClipEvent, Selection};
use crate::conn::Conn;
use crate::fake::*;
use crate::proto::{self, atom, op};
use crate::wm::{Wm, WmEvent};

const REQ: u32 = 0x0060_0001;
const REQ2: u32 = 0x0060_0002;
const OWNER: u32 = 0x0070_0001;
const OWNER2: u32 = 0x0070_0002;

struct C {
    fake: Shared<Fake>,
    conn: Conn,
    wm: Wm,
    clip: Clip,
    wm_events: Vec<WmEvent>,
    start_events: Vec<ClipEvent>,
}

fn start(prep: impl FnOnce(&mut Fake)) -> C {
    let fake = Fake::new();
    {
        let mut f = fake.borrow_mut();
        f.sel_sim = true;
        prep(&mut f);
    }
    let mut conn = Conn::setup(FakeStream(fake.clone())).unwrap();
    let wm = Wm::new(&mut conn).unwrap();
    let clip = Clip::new(&mut conn, &wm).unwrap();
    let mut c = C { fake, conn, wm, clip, wm_events: Vec::new(), start_events: Vec::new() };
    let e = c.pump();
    assert!(c.clip.ready());
    assert!(e.iter().all(|e| matches!(e, ClipEvent::XOwns { .. })), "{e:?}");
    c.start_events = e;
    c
}

impl C {
    fn a(&self, name: &str) -> u32 {
        self.fake.borrow_mut().atom(name)
    }
    fn clipboard(&self) -> u32 {
        self.a("CLIPBOARD")
    }
    /// Flushes, reads and hands every message to the window manager and Clip until both sides
    /// are quiet; returns Clip's events.
    fn pump(&mut self) -> Vec<ClipEvent> {
        let mut all = Vec::new();
        for _ in 0..1_000_000 {
            self.conn.flush().unwrap();
            let evs = self.conn.read_events().unwrap();
            if evs.is_empty() {
                all.extend(self.clip.tick(&mut self.conn, Instant::now()));
                self.conn.flush().unwrap();
                if !self.conn.wants_write() && self.fake.borrow().out.is_empty() {
                    return all;
                }
                continue;
            }
            for e in &evs {
                self.wm_events.extend(self.wm.handle(&mut self.conn, e));
                all.extend(self.clip.handle(&mut self.conn, e));
            }
        }
        panic!("never quiet");
    }
    fn tick(&mut self, after: Duration) -> Vec<ClipEvent> {
        let mut e = self.clip.tick(&mut self.conn, Instant::now() + after);
        e.extend(self.pump());
        e
    }
    fn prop(&self, w: u32, p: u32) -> Option<(u32, u8, Vec<u8>)> {
        self.fake.borrow().props.get(&(w, p)).cloned()
    }
    fn ask(&mut self, requestor: u32, sel: u32, target: u32, property: u32) -> Vec<ClipEvent> {
        self.fake.borrow_mut().x_ask(requestor, sel, target, property);
        self.pump()
    }
    fn notifies(&self, requestor: u32) -> Vec<(u32, u32)> {
        self.fake.borrow().notifies(requestor)
    }
    fn offer(&mut self, sel: Selection, mimes: &[&str]) -> Vec<ClipEvent> {
        let m: Vec<String> = mimes.iter().map(|s| s.to_string()).collect();
        self.clip.offer(&mut self.conn, sel, &m);
        self.pump()
    }
    fn answer(&mut self, id: u64, bytes: &[u8]) -> bool {
        let ok = self.clip.answer(&mut self.conn, id, bytes.to_vec());
        self.pump();
        ok
    }
    /// Plays an X requestor reading an INCR answer: deletes each piece until the empty one.
    fn read_incr(&mut self, w: u32, p: u32) -> (u32, Vec<u8>) {
        let (t, _, v) = self.prop(w, p).expect("the INCR property");
        assert_eq!(t, self.a("INCR"));
        let len = u32::from_le_bytes(v[..4].try_into().unwrap()) as usize;
        self.fake.borrow_mut().del_prop(w, p);
        self.pump();
        let mut got = Vec::new();
        let mut ty = 0;
        for _ in 0..100_000 {
            let (t, _, v) = self.prop(w, p).expect("a piece");
            ty = t;
            self.fake.borrow_mut().del_prop(w, p);
            self.pump();
            if v.is_empty() {
                assert_eq!(got.len(), len, "the INCR length said first");
                return (ty, got);
            }
            assert!(v.len() <= self.clip.chunk());
            got.extend(v);
        }
        panic!("INCR never ended ({ty})");
    }
    /// A simulated X client's data: target name to (type name, format, bytes).
    fn source(&self, window: u32, data: &[(&str, &str, &[u8])], incr_over: usize) -> XSource {
        let mut d = HashMap::new();
        for (target, ty, bytes) in data {
            d.insert(self.a(target), (self.a(ty), 8, bytes.to_vec()));
        }
        XSource { window, data: d, incr_over, silent: false }
    }
    fn with_targets(&self, mut src: XSource, targets: &[&str]) -> XSource {
        let list: Vec<u8> = targets.iter().flat_map(|t| self.a(t).to_le_bytes()).collect();
        src.data.insert(self.a("TARGETS"), (atom::ATOM, 32, list));
        src
    }
    fn x_take(&mut self, sel: u32, src: XSource) -> Vec<ClipEvent> {
        self.fake.borrow_mut().x_take(sel, src);
        self.pump()
    }
    fn fetch(&mut self, sel: Selection, mime: &str) -> (u64, Vec<ClipEvent>) {
        let id = self.clip.fetch(&mut self.conn, sel, mime);
        (id, self.pump())
    }
}


fn data_of(e: &[ClipEvent], id: u64) -> Option<Vec<u8>> {
    e.iter().find_map(|e| match e {
        ClipEvent::Data { fetch_id, bytes } if *fetch_id == id => Some(bytes.clone()),
        _ => None,
    })
}

fn failed(e: &[ClipEvent], id: u64) -> bool {
    e.iter().any(|e| matches!(e, ClipEvent::Failed { fetch_id } if *fetch_id == id))
}

fn wanted(e: &[ClipEvent]) -> Vec<(u64, Selection, String)> {
    e.iter()
        .filter_map(|e| match e {
            ClipEvent::Wanted { request_id, selection, mime } => Some((*request_id, *selection, mime.clone())),
            _ => None,
        })
        .collect()
}

fn pseudo(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (x >> 16) as u8
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Encoding

#[test]
fn selection_requests_bytes() {
    let w = 0x0040_0002u32.to_le_bytes();
    let cat = |parts: &[&[u8]]| parts.concat();
    let mut b = Vec::new();
    proto::convert_selection(&mut b, 0x0040_0002, 1, 31, 300, 0);
    assert_eq!(b, cat(&[&[24, 0, 6, 0], &w, &[1, 0, 0, 0], &[31, 0, 0, 0], &[0x2c, 1, 0, 0], &[0; 4]]));
    b.clear();
    proto::get_selection_owner(&mut b, 1);
    assert_eq!(b, [23, 0, 2, 0, 1, 0, 0, 0]);
    b.clear();
    proto::get_atom_name(&mut b, 0x1234);
    assert_eq!(b, [17, 0, 2, 0, 0x34, 0x12, 0, 0]);
    b.clear();
    proto::xfixes_query_version(&mut b, 144, 5, 0);
    assert_eq!(b, cat(&[&[144, 0, 3, 0], &[5, 0, 0, 0], &[0; 4]]));
    b.clear();
    proto::xfixes_select_selection_input(&mut b, 144, 0x0040_0002, 1, 7);
    assert_eq!(b, cat(&[&[144, 2, 4, 0], &w, &[1, 0, 0, 0], &[7, 0, 0, 0]]));
    b.clear();
    proto::get_property(&mut b, true, 0x0040_0002, 300, 0, 2, 3);
    assert_eq!(b[1], 1, "GetProperty's delete byte");
    let e = proto::selection_notify(99, 0x0040_0002, 1, 31, 300);
    let mut want = [0u8; 32];
    want[0] = 31;
    want[4] = 99;
    want[8..12].copy_from_slice(&w);
    want[12] = 1;
    want[16] = 31;
    want[20..22].copy_from_slice(&300u16.to_le_bytes());
    assert_eq!(e, want);
    assert_eq!(proto::parse_event(&e), proto::XEvent::SelectionNotify { time: 99, requestor: 0x0040_0002, selection: 1, target: 31, property: 300 });
}

#[test]
fn replies_owner_and_atom_name_parsed() {
    let mut m = vec![1u8, 0, 1, 0, 0, 0, 0, 0];
    m.extend_from_slice(&0x0070_0001u32.to_le_bytes());
    m.resize(32, 0);
    assert_eq!(proto::parse_reply(proto::ReplyKind::Owner, &m), Some(proto::Reply::Owner(0x0070_0001)));
    let name = "text/plain;charset=utf-8";
    let mut m = vec![1u8, 0, 1, 0, 7, 0, 0, 0];
    m.extend_from_slice(&(name.len() as u16).to_le_bytes());
    m.resize(32, 0);
    m.extend_from_slice(name.as_bytes());
    m.resize(32 + 28, 0);
    assert_eq!(proto::parse_reply(proto::ReplyKind::AtomName, &m), Some(proto::Reply::AtomName(name.into())));
    // A name longer than the reply holds is a short reply.
    m[8] = 200;
    assert_eq!(proto::parse_reply(proto::ReplyKind::AtomName, &m), None);
    // Latin-1 names read as Latin-1.
    let mut m = vec![1u8, 0, 1, 0, 1, 0, 0, 0, 2, 0];
    m.resize(32, 0);
    m.extend_from_slice(&[b'a', 0xe9, 0, 0]);
    assert_eq!(proto::parse_reply(proto::ReplyKind::AtomName, &m), Some(proto::Reply::AtomName("aé".into())));
}

#[test]
fn text_conversions() {
    assert_eq!(clip::utf8_to_latin1("café ไผ่".as_bytes()), b"caf\xe9 ???");
    assert_eq!(clip::utf8_to_latin1(&[b'a', 0xff, b'b']), b"a?b");
    assert_eq!(clip::latin1_to_utf8(b"caf\xe9"), "café".as_bytes());
}

// ---------------------------------------------------------------------------------------------
// Start

#[test]
fn starts_beside_the_wm_unseen_by_it() {
    let c = start(|_| {});
    assert!(c.clip.has_xfixes());
    let w = c.clip.window();
    let log = c.fake.borrow().logged(op::CREATE_WINDOW).into_iter().cloned().collect::<Vec<_>>();
    let mine = log.iter().find(|r| proto::get32(r, 4) == w).expect("Clip's window made");
    assert_eq!(proto::get32(mine, 8), c.wm.check_window(), "a child of the WM's check window");
    assert_eq!(proto::get16(mine, 22), 2, "InputOnly");
    assert!(c.fake.borrow().watched.contains(&w), "PropertyChange on its window");
    let cb = c.clipboard();
    let sel = c.fake.borrow().xfixes_sel.clone();
    assert_eq!(sel.get(&(w, cb)), Some(&7));
    assert_eq!(sel.get(&(w, atom::PRIMARY)), Some(&7));
    assert_eq!(c.wm.window_count(), 0);
    assert!(c.wm_events.is_empty(), "{:?}", c.wm_events);
    assert_eq!(c.clip.pending_count(), 0);
    assert!(c.start_events.is_empty());
}

#[test]
fn an_x_owner_before_the_start_is_seen() {
    let c = start(|f| {
        let mut src = XSource { window: OWNER, incr_over: 1 << 20, ..XSource::default() };
        let (t, u) = (f.atom("TARGETS"), f.atom("UTF8_STRING"));
        src.data.insert(t, (atom::ATOM, 32, [t, u].iter().flat_map(|a| a.to_le_bytes()).collect()));
        let cb = f.atom("CLIPBOARD");
        f.owners.insert(cb, (OWNER, 1));
        f.sources.insert(cb, src);
    });
    assert_eq!(c.start_events, [ClipEvent::XOwns { selection: Selection::Clipboard, mime_types: vec!["text/plain;charset=utf-8".into(), "UTF8_STRING".into(), "text/plain".into()] }]);
    assert_eq!(c.clip.x_owner(Selection::Clipboard), Some(OWNER));
}

/// A fetch made at once after the start, while an X client already owns CLIPBOARD (`x-try paste`
/// on QEMU, 2026-12-12): the owner the start learns is the one asked, not a change that ends it.
#[test]
fn a_fetch_at_the_start_waits_for_the_owner_and_gets_its_data() {
    let fake = Fake::new();
    {
        let mut f = fake.borrow_mut();
        f.sel_sim = true;
        let mut src = XSource { window: OWNER, incr_over: 1 << 20, ..XSource::default() };
        let (t, u) = (f.atom("TARGETS"), f.atom("UTF8_STRING"));
        src.data.insert(t, (atom::ATOM, 32, [t, u].iter().flat_map(|a| a.to_le_bytes()).collect()));
        src.data.insert(u, (u, 8, "ไผ่ from Wayland".as_bytes().to_vec()));
        let cb = f.atom("CLIPBOARD");
        f.owners.insert(cb, (OWNER, 1));
        f.sources.insert(cb, src);
    }
    let mut conn = Conn::setup(FakeStream(fake.clone())).unwrap();
    let root = conn.root();
    let mut clip = Clip::with_parent(&mut conn, root).unwrap();
    let id = clip.fetch(&mut conn, Selection::Clipboard, "text/plain;charset=utf-8");
    let mut evs = Vec::new();
    for _ in 0..100 {
        conn.flush().unwrap();
        for e in conn.read_events().unwrap() {
            evs.extend(clip.handle(&mut conn, &e));
        }
    }
    assert_eq!(data_of(&evs, id).as_deref(), Some("ไผ่ from Wayland".as_bytes()), "{evs:?}");
    assert_eq!(clip.fetch_count(), 0);
}

#[test]
fn offer_before_ready_waits_for_it() {
    let fake = Fake::new();
    fake.borrow_mut().sel_sim = true;
    let mut conn = Conn::setup(FakeStream(fake.clone())).unwrap();
    let wm = Wm::new(&mut conn).unwrap();
    let mut clip = Clip::new(&mut conn, &wm).unwrap();
    assert!(!clip.ready());
    clip.offer(&mut conn, Selection::Primary, &["text/plain".to_string()]);
    let early = clip.fetch(&mut conn, Selection::Clipboard, "text/plain");
    let mut evs = Vec::new();
    for _ in 0..100 {
        conn.flush().unwrap();
        for e in conn.read_events().unwrap() {
            evs.extend(clip.handle(&mut conn, &e));
        }
    }
    assert!(clip.ready());
    assert_eq!(fake.borrow().owners.get(&atom::PRIMARY).map(|o| o.0), Some(clip.window()));
    // Nobody owns CLIPBOARD: the early fetch is refused by the server.
    assert!(failed(&evs, early), "{evs:?}");
}

#[test]
fn a_server_without_xfixes_is_polled() {
    let mut c = start(|f| f.no_xfixes = true);
    assert!(!c.clip.has_xfixes());
    assert!(c.clip.next_deadline().is_some());
    let cb = c.clipboard();
    let src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"x")], 1 << 20), &["UTF8_STRING"]);
    let e = c.x_take(cb, src);
    assert!(e.is_empty(), "no XFIXES, no news yet: {e:?}");
    let e = c.tick(clip::POLL + Duration::from_millis(10));
    assert!(e.iter().any(|e| matches!(e, ClipEvent::XOwns { selection: Selection::Clipboard, .. })), "{e:?}");
    // The same owner seen again by the next poll says nothing new.
    let e = c.tick(2 * clip::POLL + Duration::from_millis(20));
    assert!(e.is_empty(), "{e:?}");
}

// ---------------------------------------------------------------------------------------------
// Wayland to X

#[test]
fn offer_answers_targets_and_timestamp_itself() {
    let mut c = start(|_| {});
    let e = c.offer(Selection::Clipboard, &["text/plain;charset=utf-8", "image/png", "image/png", ""]);
    assert!(e.is_empty(), "{e:?}");
    let cb = c.clipboard();
    let w = c.clip.window();
    assert_eq!(c.fake.borrow().owners.get(&cb).map(|o| o.0), Some(w));
    assert!(c.clip.owns(Selection::Clipboard));
    let p = c.a("P");
    let targets = c.a("TARGETS");
    let e = c.ask(REQ, cb, targets, p);
    assert!(e.is_empty(), "TARGETS needs no compositor: {e:?}");
    let (t, f, v) = c.prop(REQ, p).unwrap();
    assert_eq!((t, f), (atom::ATOM, 32));
    let got: Vec<u32> = v.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
    let want = [targets, c.a("TIMESTAMP"), c.a("UTF8_STRING"), c.a("TEXT"), atom::STRING, c.a("text/plain;charset=utf-8"), c.a("image/png")];
    assert_eq!(got, want);
    assert_eq!(c.notifies(REQ), vec![(targets, p)]);
    // TIMESTAMP: the time the server gave our ownership.
    let owned = c.fake.borrow().owners[&cb].1;
    let ts = c.a("TIMESTAMP");
    c.ask(REQ, cb, ts, p);
    assert_eq!(c.prop(REQ, p), Some((atom::INTEGER, 32, owned.to_le_bytes().to_vec())));
    // An obsolete client's None property: the target is the property.
    c.ask(REQ2, cb, targets, 0);
    assert!(c.prop(REQ2, targets).is_some());
    assert_eq!(c.notifies(REQ2), vec![(targets, targets)]);
}

#[test]
fn wanted_answered_as_utf8_string_and_latin1() {
    let mut c = start(|_| {});
    c.offer(Selection::Clipboard, &["text/plain;charset=utf-8", "image/png"]);
    let (cb, p, utf8) = (c.clipboard(), c.a("P"), c.a("UTF8_STRING"));
    let e = c.ask(REQ, cb, utf8, p);
    let w = wanted(&e);
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].1, w[0].2.as_str()), (Selection::Clipboard, "text/plain;charset=utf-8"));
    assert!(c.answer(w[0].0, "ไผ่ bamboo".as_bytes()));
    assert_eq!(c.prop(REQ, p), Some((utf8, 8, "ไผ่ bamboo".as_bytes().to_vec())));
    assert_eq!(c.notifies(REQ), vec![(utf8, p)]);
    // Answered once only.
    assert!(!c.answer(w[0].0, b"again"));
    // STRING: Latin-1, what cannot be said in it a '?'.
    let e = c.ask(REQ, cb, atom::STRING, p);
    let w = wanted(&e);
    c.answer(w[0].0, "café ไผ่".as_bytes());
    assert_eq!(c.prop(REQ, p), Some((atom::STRING, 8, b"caf\xe9 ???".to_vec())));
    // TEXT: UTF8_STRING.
    let text = c.a("TEXT");
    let e = c.ask(REQ, cb, text, p);
    c.answer(wanted(&e)[0].0, b"t");
    assert_eq!(c.prop(REQ, p).unwrap().0, utf8);
    // A MIME type by its own name.
    let png = c.a("image/png");
    let e = c.ask(REQ, cb, png, p);
    let w = wanted(&e);
    assert_eq!(w[0].2, "image/png");
    c.answer(w[0].0, &[0x89, b'P', b'N', b'G']);
    assert_eq!(c.prop(REQ, p), Some((png, 8, vec![0x89, b'P', b'N', b'G'])));
    // Zero-length data is a real answer.
    let e = c.ask(REQ, cb, utf8, p);
    c.answer(wanted(&e)[0].0, &[]);
    assert_eq!(c.prop(REQ, p), Some((utf8, 8, vec![])));
    assert_eq!(c.notifies(REQ).last(), Some(&(utf8, p)));
    assert_eq!(c.clip.request_count(), 0);
}

#[test]
fn targets_not_offered_and_selections_not_owned_are_refused() {
    let mut c = start(|_| {});
    c.offer(Selection::Clipboard, &["image/png"]);
    let (cb, p) = (c.clipboard(), c.a("P"));
    for t in ["image/jpeg", "UTF8_STRING", "MULTIPLE", "SAVE_TARGETS"] {
        let ta = c.a(t);
        let e = c.ask(REQ, cb, ta, p);
        assert!(wanted(&e).is_empty(), "{t}: {e:?}");
        assert_eq!(c.notifies(REQ).last(), Some(&(ta, 0)), "{t}");
    }
    // PRIMARY is not ours: a request that names Clip's window for it is refused.
    let w = c.clip.window();
    c.fake.borrow_mut().event(ev_selection_request(1, w, REQ2, atom::PRIMARY, atom::STRING, p));
    let e = c.pump();
    assert!(e.is_empty());
    assert_eq!(c.notifies(REQ2), vec![(atom::STRING, 0)]);
    // A request older than our ownership is refused too (ICCCM 2.2).
    let png = c.a("image/png");
    c.fake.borrow_mut().event(ev_selection_request(1, w, REQ2, cb, png, p));
    let e = c.pump();
    assert!(wanted(&e).is_empty());
    assert_eq!(c.notifies(REQ2).last(), Some(&(png, 0)));
    // A SelectionRequest for another owner (the WM's WM_S0) is not Clip's to answer.
    let check = c.wm.check_window();
    let wm_s0 = c.a("WM_S0");
    c.fake.borrow_mut().event(ev_selection_request(0, check, REQ2, wm_s0, png, p));
    let before = c.notifies(REQ2).len();
    c.pump();
    assert_eq!(c.notifies(REQ2).len(), before);
}

#[test]
fn refuse_and_two_requests_at_once() {
    let mut c = start(|_| {});
    c.offer(Selection::Clipboard, &["text/plain;charset=utf-8"]);
    let (cb, p, q, utf8) = (c.clipboard(), c.a("P"), c.a("Q"), c.a("UTF8_STRING"));
    let mut ids = Vec::new();
    ids.extend(wanted(&c.ask(REQ, cb, utf8, p)));
    ids.extend(wanted(&c.ask(REQ2, cb, utf8, q)));
    // The same requestor and property again, while the first waits: refused.
    let e = c.ask(REQ, cb, utf8, p);
    assert!(wanted(&e).is_empty());
    assert_eq!(c.notifies(REQ), vec![(utf8, 0)]);
    assert_eq!(ids.len(), 2);
    assert_eq!(c.clip.request_count(), 2);
    // Answered out of order.
    c.answer(ids[1].0, b"second");
    assert!(c.clip.refuse(&mut c.conn, ids[0].0));
    c.pump();
    assert_eq!(c.prop(REQ2, q).unwrap().2, b"second");
    assert_eq!(c.notifies(REQ2), vec![(utf8, q)]);
    assert_eq!(c.notifies(REQ), vec![(utf8, 0), (utf8, 0)]);
    assert!(!c.clip.refuse(&mut c.conn, ids[0].0));
    assert_eq!(c.clip.request_count(), 0);
}

#[test]
fn incr_round_trip_to_an_x_requestor() {
    let mut c = start(|f| f.max_request = 1024);
    assert_eq!(c.clip.chunk(), 4072);
    c.offer(Selection::Clipboard, &["image/png"]);
    let (cb, p, png) = (c.clipboard(), c.a("P"), c.a("image/png"));
    let data = pseudo(100_003, 7);
    let w = wanted(&c.ask(REQ, cb, png, p));
    assert!(c.answer(w[0].0, &data));
    assert_eq!(c.clip.sending_bytes(), data.len());
    assert_eq!(c.notifies(REQ), vec![(png, p)]);
    assert!(c.fake.borrow().watched.contains(&REQ), "PropertyChange selected on the requestor");
    let (ty, got) = c.read_incr(REQ, p);
    assert_eq!(ty, png);
    assert_eq!(got, data);
    assert_eq!(c.clip.sending_bytes(), 0);
    assert_eq!(c.clip.request_count(), 0);
    assert!(c.clip.next_deadline().is_none());
}

#[test]
fn incr_requestor_destroyed_or_silent() {
    let mut c = start(|f| f.max_request = 1024);
    c.offer(Selection::Clipboard, &["image/png"]);
    let (cb, p, png) = (c.clipboard(), c.a("P"), c.a("image/png"));
    // Destroyed mid-transfer: the next write's BadWindow ends it.
    let w = wanted(&c.ask(REQ, cb, png, p));
    c.answer(w[0].0, &pseudo(20_000, 1));
    c.fake.borrow_mut().del_prop(REQ, p);
    c.pump();
    c.fake.borrow_mut().destroyed.insert(REQ);
    c.fake.borrow_mut().del_prop(REQ, p);
    let e = c.pump();
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(c.clip.request_count(), 0);
    assert_eq!(c.clip.sending_bytes(), 0);
    // A requestor that stops deleting: ended after STEP.
    let w = wanted(&c.ask(REQ2, cb, png, p));
    c.answer(w[0].0, &pseudo(20_000, 2));
    assert_eq!(c.clip.request_count(), 1);
    let e = c.tick(clip::STEP - Duration::from_secs(1));
    assert!(e.is_empty());
    assert_eq!(c.clip.request_count(), 1);
    c.tick(clip::STEP + Duration::from_secs(1));
    assert_eq!(c.clip.request_count(), 0);
    assert_eq!(c.clip.sending_bytes(), 0);
}

#[test]
fn waiting_request_cancelled_by_destroy_or_time() {
    let mut c = start(|_| {});
    c.offer(Selection::Clipboard, &["text/plain"]);
    let (cb, p) = (c.clipboard(), c.a("P"));
    let w = wanted(&c.ask(REQ, cb, atom::STRING, p));
    assert_eq!(w[0].2, "text/plain");
    c.fake.borrow_mut().event(ev_destroy_notify(REQ));
    let e = c.pump();
    assert_eq!(e, vec![ClipEvent::Cancelled { request_id: w[0].0 }]);
    assert!(!c.answer(w[0].0, b"late"));
    // Never answered: refused and cancelled after ANSWER_WAIT.
    let w = wanted(&c.ask(REQ2, cb, atom::STRING, p));
    let e = c.tick(clip::ANSWER_WAIT + Duration::from_secs(1));
    assert_eq!(e, vec![ClipEvent::Cancelled { request_id: w[0].0 }]);
    assert_eq!(c.notifies(REQ2), vec![(atom::STRING, 0)]);
}

#[test]
fn requests_capped() {
    let mut c = start(|f| f.log_on = false);
    c.offer(Selection::Clipboard, &["text/plain;charset=utf-8"]);
    let (cb, p, utf8) = (c.clipboard(), c.a("P"), c.a("UTF8_STRING"));
    for i in 0..40 {
        c.fake.borrow_mut().x_ask(0x0060_1000 + i, cb, utf8, p);
    }
    let e = c.pump();
    assert_eq!(wanted(&e).len(), clip::MAX_REQUESTS);
    let refused = (0..40).filter(|i| c.notifies(0x0060_1000 + i) == vec![(utf8, 0)]).count();
    assert_eq!(refused, 40 - clip::MAX_REQUESTS);
}

#[test]
fn lost_to_an_x_client_and_clear() {
    let mut c = start(|_| {});
    c.offer(Selection::Clipboard, &["text/plain;charset=utf-8"]);
    let cb = c.clipboard();
    let src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"x")], 1 << 20), &["UTF8_STRING"]);
    let e = c.x_take(cb, src);
    assert_eq!(e.iter().filter(|e| matches!(e, ClipEvent::Lost { selection: Selection::Clipboard })).count(), 1, "{e:?}");
    assert!(matches!(e.last(), Some(ClipEvent::XOwns { selection: Selection::Clipboard, .. })), "{e:?}");
    assert!(!c.clip.owns(Selection::Clipboard));
    // The compositor clearing its (lost) selection does not touch the X client's.
    c.clip.clear(&mut c.conn, Selection::Clipboard);
    c.pump();
    assert_eq!(c.fake.borrow().owners.get(&cb).map(|o| o.0), Some(OWNER));
    // Offered again, then cleared: nobody owns it, and no XCleared (it was ours).
    c.offer(Selection::Clipboard, &["text/plain;charset=utf-8"]);
    c.clip.clear(&mut c.conn, Selection::Clipboard);
    let e = c.pump();
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(c.fake.borrow().owners.get(&cb), None);
    // An empty offer is a clear.
    c.offer(Selection::Primary, &["text/plain"]);
    let e = c.offer(Selection::Primary, &[]);
    assert!(e.is_empty());
    assert_eq!(c.fake.borrow().owners.get(&atom::PRIMARY), None);
}

#[test]
fn an_x_client_taking_it_just_before_our_offer_is_not_a_loss() {
    let mut c = start(|_| {});
    let cb = c.clipboard();
    // The X client's take reaches the server before our SetSelectionOwner: its XFIXES event
    // comes to us with a sequence number before our request's.
    let src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"x")], 1 << 20), &["UTF8_STRING"]);
    c.fake.borrow_mut().x_take(cb, src);
    let m = vec!["text/plain".to_string()];
    c.clip.offer(&mut c.conn, Selection::Clipboard, &m);
    let e = c.pump();
    assert!(e.is_empty(), "{e:?}");
    assert!(c.clip.owns(Selection::Clipboard));
    assert_eq!(c.fake.borrow().owners[&cb].0, c.clip.window());
}

// ---------------------------------------------------------------------------------------------
// X to Wayland

#[test]
fn x_owns_and_fetches() {
    let mut c = start(|_| {});
    let cb = c.clipboard();
    let png = [0x89u8, b'P', b'N', b'G', 0, 1, 2];
    let src = c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", "สวัสดี".as_bytes()), ("STRING", "STRING", b"caf\xe9"), ("image/png", "image/png", &png)], 1 << 20);
    let src = c.with_targets(src, &["TARGETS", "UTF8_STRING", "STRING", "image/png", "COMPOUND_TEXT"]);
    let e = c.x_take(cb, src);
    assert_eq!(
        e,
        vec![ClipEvent::XOwns {
            selection: Selection::Clipboard,
            mime_types: vec!["text/plain;charset=utf-8".into(), "UTF8_STRING".into(), "text/plain".into(), "STRING".into(), "image/png".into()]
        }]
    );
    assert_eq!(c.clip.x_owner(Selection::Clipboard), Some(OWNER));
    let (id, e) = c.fetch(Selection::Clipboard, "text/plain;charset=utf-8");
    assert_eq!(data_of(&e, id), Some("สวัสดี".as_bytes().to_vec()));
    let (id, e) = c.fetch(Selection::Clipboard, "image/png");
    assert_eq!(data_of(&e, id), Some(png.to_vec()));
    // text/plain is read as STRING and given as UTF-8; "STRING" itself stays Latin-1.
    let (id, e) = c.fetch(Selection::Clipboard, "text/plain");
    assert_eq!(data_of(&e, id), Some("café".as_bytes().to_vec()));
    let (id, e) = c.fetch(Selection::Clipboard, "STRING");
    assert_eq!(data_of(&e, id), Some(b"caf\xe9".to_vec()));
    // Several fetches at once: one conversion at a time, each answered.
    let ids: Vec<u64> = (0..5).map(|i| c.clip.fetch(&mut c.conn, Selection::Clipboard, if i % 2 == 0 { "image/png" } else { "UTF8_STRING" })).collect();
    let e = c.pump();
    for (i, id) in ids.iter().enumerate() {
        assert!(data_of(&e, *id).is_some(), "fetch {i}: {e:?}");
    }
    assert_eq!(c.clip.fetch_count(), 0);
    // The same client setting the selection again (new content): XOwns again.
    let src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"new")], 1 << 20), &["UTF8_STRING"]);
    let e = c.x_take(cb, src);
    assert!(matches!(&e[..], [ClipEvent::XOwns { .. }]), "{e:?}");
    let (id, e) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    assert_eq!(data_of(&e, id), Some(b"new".to_vec()));
}

#[test]
fn fetch_incr_and_large_properties() {
    let mut c = start(|_| {});
    let cb = c.clipboard();
    let big = pseudo(1_500_000, 3);
    let huge = pseudo(2_600_000, 4);
    let mut src = c.with_targets(c.source(OWNER, &[("image/png", "image/png", &big)], 64 << 10), &["image/png"]);
    // Above the INCR limit, but a plain property the owner made larger than one reply: read
    // in pieces.
    src.incr_over = 4 << 20;
    src.data.insert(c.a("image/bmp"), (c.a("image/bmp"), 8, huge.clone()));
    c.x_take(cb, src.clone());
    let (id, e) = c.fetch(Selection::Clipboard, "image/bmp");
    assert_eq!(data_of(&e, id).map(|d| d.len()), Some(huge.len()));
    assert_eq!(data_of(&e, id), Some(huge));
    // INCR: 64 KiB pieces.
    src.incr_over = 64 << 10;
    c.x_take(cb, src);
    let (id, e) = c.fetch(Selection::Clipboard, "image/png");
    assert_eq!(data_of(&e, id), Some(big));
    assert!(c.fake.borrow().incr_out.is_empty(), "the owner saw the end");
    let w = c.clip.window();
    assert!(c.fake.borrow().props.keys().all(|(pw, _)| *pw != w), "nothing left on Clip's window");
}

#[test]
fn fetch_refused_unknown_and_zero_length() {
    let mut c = start(|_| {});
    let cb = c.clipboard();
    let src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"")], 1 << 20), &["UTF8_STRING"]);
    c.x_take(cb, src);
    let (id, e) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    assert_eq!(data_of(&e, id), Some(vec![]));
    // Not among the targets: the owner refuses (property None).
    let (id, e) = c.fetch(Selection::Clipboard, "application/x-nothing");
    assert!(failed(&e, id), "{e:?}");
    // PRIMARY has no owner: the server refuses.
    let (id, e) = c.fetch(Selection::Primary, "UTF8_STRING");
    assert!(failed(&e, id), "{e:?}");
    // Clip owns PRIMARY: a fetch would ask itself; it fails at once.
    c.offer(Selection::Primary, &["text/plain"]);
    let (id, e) = c.fetch(Selection::Primary, "text/plain");
    assert!(failed(&e, id), "{e:?}");
    assert_eq!(c.clip.fetch_count(), 0);
}

#[test]
fn targets_refused_gives_text_types() {
    let mut c = start(|_| {});
    let cb = c.clipboard();
    let src = c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"old client")], 1 << 20);
    let e = c.x_take(cb, src);
    assert_eq!(
        e,
        vec![ClipEvent::XOwns { selection: Selection::Clipboard, mime_types: vec!["text/plain;charset=utf-8".into(), "UTF8_STRING".into(), "text/plain".into(), "STRING".into()] }]
    );
    let (id, e) = c.fetch(Selection::Clipboard, "text/plain;charset=utf-8");
    assert_eq!(data_of(&e, id), Some(b"old client".to_vec()));
}

#[test]
fn owner_changes_or_goes_during_a_fetch() {
    let mut c = start(|_| {});
    let cb = c.clipboard();
    let src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"a")], 1 << 20), &["UTF8_STRING"]);
    c.x_take(cb, src);
    c.fake.borrow_mut().sources.get_mut(&cb).unwrap().silent = true;
    let (id, e) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    assert!(e.is_empty());
    let src = c.with_targets(c.source(OWNER2, &[("UTF8_STRING", "UTF8_STRING", b"b")], 1 << 20), &["UTF8_STRING"]);
    let e = c.x_take(cb, src);
    assert!(failed(&e, id), "{e:?}");
    assert!(matches!(e.last(), Some(ClipEvent::XOwns { .. })));
    let (id2, e) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    assert_eq!(data_of(&e, id2), Some(b"b".to_vec()));
    // The owner's window destroyed (XFIXES subtype 1): XCleared, a fetch under way fails.
    c.fake.borrow_mut().sources.get_mut(&cb).unwrap().silent = true;
    let (id3, _) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    c.fake.borrow_mut().x_gone(cb, 1);
    let e = c.pump();
    assert!(failed(&e, id3));
    assert_eq!(e.last(), Some(&ClipEvent::XCleared { selection: Selection::Clipboard }));
    assert_eq!(c.clip.x_owner(Selection::Clipboard), None);
    // Gone again: nothing more to say.
    c.fake.borrow_mut().x_gone(cb, 2);
    assert!(c.pump().is_empty());
}

/// The owner changes while a fetch is asked of it and another waits behind: the one asked ends,
/// the one waiting asks the new owner (what is on the clipboard now), and so does one made
/// while the client knew no owner yet that our own ownership then changed (x-try on QEMU).
#[test]
fn a_waiting_fetch_asks_the_new_owner() {
    let mut c = start(|_| {});
    let cb = c.clipboard();
    let src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"a")], 1 << 20), &["UTF8_STRING"]);
    c.x_take(cb, src);
    c.fake.borrow_mut().sources.get_mut(&cb).unwrap().silent = true;
    let (asked, e) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    assert!(e.is_empty());
    let (waiting, e) = c.fetch(Selection::Clipboard, "text/plain;charset=utf-8");
    assert!(e.is_empty());
    let src = c.with_targets(c.source(OWNER2, &[("UTF8_STRING", "UTF8_STRING", "ไผ่".as_bytes())], 1 << 20), &["UTF8_STRING"]);
    let mut e = c.x_take(cb, src);
    e.extend(c.pump());
    assert!(failed(&e, asked), "{e:?}");
    assert_eq!(data_of(&e, waiting).as_deref(), Some("ไผ่".as_bytes()), "{e:?}");
    assert_eq!(c.clip.fetch_count(), 0);
}

#[test]
fn fetch_times_out_and_its_property_rests() {
    let mut c = start(|_| {});
    let cb = c.clipboard();
    let mut src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"a")], 1 << 20), &["UTF8_STRING"]);
    c.x_take(cb, src.clone());
    c.fake.borrow_mut().sources.get_mut(&cb).unwrap().silent = true;
    let (id, _) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    let e = c.tick(clip::STEP + Duration::from_secs(1));
    assert!(failed(&e, id), "{e:?}");
    // The next fetch uses another property while that one rests; a late write to the resting
    // one is thrown away.
    src.silent = false;
    c.fake.borrow_mut().sources.insert(cb, src);
    let (id2, e) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    assert_eq!(data_of(&e, id2), Some(b"a".to_vec()));
    let (w, slot0) = (c.clip.window(), c.a("_PHAI_CLIP_0"));
    let utf8 = c.a("UTF8_STRING");
    c.fake.borrow_mut().put_prop(w, slot0, utf8, 8, b"late");
    c.pump();
    assert!(c.prop(w, slot0).is_none());
    assert!(c.clip.next_deadline().is_some());
    c.tick(3 * clip::STEP);
    assert!(c.clip.next_deadline().is_none());
}

#[test]
fn fetch_larger_than_the_cap_fails() {
    let mut c = start(|f| f.log_on = false);
    let cb = c.clipboard();
    // A plain property: its first piece says how much follows.
    let mut src = c.with_targets(c.source(OWNER, &[], 1 << 30), &["image/png"]);
    src.data.insert(c.a("image/png"), (c.a("image/png"), 8, vec![7u8; clip::MAX_FETCH + 4]));
    c.x_take(cb, src.clone());
    let (id, e) = c.fetch(Selection::Clipboard, "image/png");
    assert!(failed(&e, id), "{e:?}");
    assert_eq!(c.clip.fetch_count(), 0);
    // INCR: its lower bound says it; the owner's pieces still coming are thrown away.
    src.incr_over = 1 << 20;
    c.x_take(cb, src);
    let (id, e) = c.fetch(Selection::Clipboard, "image/png");
    assert!(failed(&e, id), "{e:?}");
    assert_eq!(c.clip.fetch_count(), 0);
    let w = c.clip.window();
    assert!(c.fake.borrow().props.keys().all(|(pw, _)| *pw != w));
    // The next fetch is not disturbed.
    let src = c.with_targets(c.source(OWNER2, &[("UTF8_STRING", "UTF8_STRING", b"ok")], 1 << 20), &["UTF8_STRING"]);
    c.x_take(cb, src);
    let (id, e) = c.fetch(Selection::Clipboard, "UTF8_STRING");
    assert_eq!(data_of(&e, id), Some(b"ok".to_vec()));
}

#[test]
fn fetches_capped() {
    let mut c = start(|f| f.log_on = false);
    let cb = c.clipboard();
    let src = c.with_targets(c.source(OWNER, &[("UTF8_STRING", "UTF8_STRING", b"a")], 1 << 20), &["UTF8_STRING"]);
    c.x_take(cb, src);
    c.fake.borrow_mut().sources.get_mut(&cb).unwrap().silent = true;
    let ids: Vec<u64> = (0..100).map(|_| c.clip.fetch(&mut c.conn, Selection::Clipboard, "UTF8_STRING")).collect();
    let e = c.pump();
    assert_eq!(c.clip.fetch_count(), clip::MAX_FETCHES);
    assert_eq!(ids.iter().filter(|id| failed(&e, **id)).count(), 100 - clip::MAX_FETCHES);
    // One at a time times out; all are over within MAX_FETCHES steps.
    let mut gone = 0;
    for i in 1..=clip::MAX_FETCHES as u32 + 1 {
        let e = c.tick(clip::STEP * (i + 1));
        gone += e.iter().filter(|e| matches!(e, ClipEvent::Failed { .. })).count();
    }
    assert_eq!(gone, clip::MAX_FETCHES);
    assert_eq!(c.clip.fetch_count(), 0);
}

// ---------------------------------------------------------------------------------------------
// Random events

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }
}

#[test]
fn random_events_and_calls_never_panic() {
    let mut c = start(|f| {
        f.log_on = false;
        f.max_request = 512;
    });
    let names = ["CLIPBOARD", "TARGETS", "TIMESTAMP", "MULTIPLE", "INCR", "UTF8_STRING", "TEXT", "image/png", "_PHAI_CLIP_0", "_PHAI_CLIP_1", "P"];
    let atoms: Vec<u32> = names.iter().map(|n| c.a(n)).chain([0, 1, atom::STRING, 9999]).collect();
    let w = c.clip.window();
    let windows = [w, 0, REQ, REQ2, OWNER, ROOT, c.wm.check_window()];
    let mut rng = Lcg(5);
    let mut ids: Vec<u64> = Vec::new();
    let mut later = Duration::ZERO;
    for round in 0..60 {
        for _ in 0..200 {
            let pick = |rng: &mut Lcg, v: &[u32]| v[rng.next() as usize % v.len()];
            let e = match rng.next() % 9 {
                0 => ev_selection_request(rng.next() % 3, pick(&mut rng, &windows), pick(&mut rng, &windows), pick(&mut rng, &atoms), pick(&mut rng, &atoms), pick(&mut rng, &atoms)),
                1 => ev_selection_clear(rng.next() % 5000, pick(&mut rng, &windows), pick(&mut rng, &atoms)),
                2 => {
                    let mut e = proto::selection_notify(0, pick(&mut rng, &windows), pick(&mut rng, &atoms), pick(&mut rng, &atoms), pick(&mut rng, &atoms));
                    e[0] |= 0x80;
                    e
                }
                3 => {
                    let mut e = ev_property_notify(pick(&mut rng, &windows), pick(&mut rng, &atoms));
                    e[16] = (rng.next() % 2) as u8;
                    e
                }
                4 => ev_xfixes_selection((rng.next() % 3) as u8, pick(&mut rng, &windows), pick(&mut rng, &windows), pick(&mut rng, &atoms), rng.next(), rng.next()),
                5 => ev_destroy_notify(pick(&mut rng, &windows)),
                _ => {
                    let mut e = [0u8; 32];
                    for b in e.iter_mut() {
                        *b = rng.next() as u8;
                    }
                    e[0] = [28, 29, 30, 31, XFIXES_EV][rng.next() as usize % 5];
                    e
                }
            };
            c.fake.borrow_mut().event(e);
            // A property put on Clip's window now and then, as an owner would.
            if rng.next().is_multiple_of(10) {
                let p = pick(&mut rng, &atoms);
                let n = (rng.next() % 9000) as usize;
                c.fake.borrow_mut().put_prop(w, p, pick(&mut rng, &atoms), 8, &vec![1; n]);
            }
            match rng.next() % 12 {
                0 => {
                    let m: Vec<String> = (0..rng.next() % 4).map(|i| ["text/plain", "image/png", "text/plain;charset=utf-8", ""][i as usize % 4].to_string()).collect();
                    c.clip.offer(&mut c.conn, Selection::ALL[rng.next() as usize % 2], &m);
                }
                1 => c.clip.clear(&mut c.conn, Selection::ALL[rng.next() as usize % 2]),
                2 => ids.push(c.clip.fetch(&mut c.conn, Selection::ALL[rng.next() as usize % 2], ["text/plain", "image/png", "x/y"][rng.next() as usize % 3])),
                3 => {
                    let n = (rng.next() % 6000) as usize;
                    c.clip.answer(&mut c.conn, u64::from(rng.next() % 400), vec![2; n]);
                }
                4 => {
                    c.clip.refuse(&mut c.conn, u64::from(rng.next() % 400));
                }
                _ => {}
            }
        }
        for e in c.pump() {
            if let ClipEvent::Wanted { request_id, .. } = e {
                if rng.next().is_multiple_of(2) {
                    c.clip.answer(&mut c.conn, request_id, vec![3; (rng.next() % 5000) as usize]);
                }
            }
        }
        if round % 10 == 9 {
            later += clip::ANSWER_WAIT;
            c.tick(later);
        }
        assert!(c.clip.request_count() <= clip::MAX_REQUESTS);
        assert!(c.clip.fetch_count() <= clip::MAX_FETCHES);
        assert!(c.clip.sending_bytes() <= clip::MAX_SENDING);
    }
    // Everything ends: after long enough nothing is left waiting.
    for i in 1..=clip::MAX_FETCHES as u32 + 4 {
        c.tick(later + clip::ANSWER_WAIT * i);
    }
    assert_eq!(c.clip.request_count(), 0);
    assert_eq!(c.clip.sending_bytes(), 0);
    assert_eq!(c.clip.pending_count(), 0);
}
