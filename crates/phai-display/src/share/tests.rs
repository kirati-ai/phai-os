//! The rules of ให้คนอื่นเข้ามาช่วยเครื่องนี้ (docs/share.md), each with its test.

use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// A socket in memory: what the program wrote waits in `to_display`; what phai-display wrote lands in
/// `to_program`. Empty reads would block, as a non-blocking socket's do.
#[derive(Clone, Default)]
struct Pipe {
    to_display: Rc<RefCell<VecDeque<u8>>>,
    to_program: Rc<RefCell<Vec<u8>>>,
    closed: Rc<RefCell<bool>>,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut q = self.to_display.borrow_mut();
        if q.is_empty() {
            return if *self.closed.borrow() { Ok(0) } else { Err(io::ErrorKind::WouldBlock.into()) };
        }
        let n = buf.len().min(q.len());
        for b in buf.iter_mut().take(n) {
            *b = q.pop_front().unwrap();
        }
        Ok(n)
    }
}

impl Write for Pipe {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.to_program.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Pipe {
    fn send(&self, m: ToDisplay) {
        self.to_display.borrow_mut().extend(m.encode());
    }
    fn send_raw(&self, b: &[u8]) {
        self.to_display.borrow_mut().extend(b.iter().copied());
    }
    /// Every message phai-display sent since the last look.
    fn got(&self) -> Vec<FromDisplay> {
        let mut buf = std::mem::take(&mut *self.to_program.borrow_mut());
        let mut v = vec![];
        while let Some(m) = FromDisplay::take(&mut buf).unwrap() {
            v.push(m);
        }
        assert!(buf.is_empty(), "a message cut short");
        v
    }
}

fn person() -> Person {
    Person { uid: 1000, login: "somchai".into() }
}

fn on() -> Allow {
    Allow::parse("allow = somchai\n")
}

fn agent() -> Peer {
    Peer { uid: Some(1000), exe: Some(AGENTS[0].into()) }
}

/// A session admitted and said hello to (control as asked), with its pipe.
fn connected(control: bool, t: Instant) -> (Share<Pipe>, Pipe) {
    let p = Pipe::default();
    let mut s = Share::default();
    assert_eq!(admit(&agent(), Some(&person()), &on(), s.busy()), Ok(()));
    s.begin(p.clone(), t, 1_766_300_700, (800, 600));
    p.send(ToDisplay::Hello { version: VERSION, control, fps: 0, who: "123 456 789".into() });
    let turn = s.turn(t, 1_766_300_700, Some(&person()), &on());
    assert!(turn.redraw && turn.ended.is_none());
    assert_eq!(p.got(), vec![FromDisplay::Granted { control, w: 800, h: 600, format: XRGB8888 }]);
    (s, p)
}

/// The switch off (as it is until the person turns it on): the agent itself is refused.
#[test]
fn the_switch_off_refuses() {
    assert_eq!(admit(&agent(), Some(&person()), &Allow::default(), false), Err(Why::Off));
    assert_eq!(admit(&agent(), Some(&person()), &Allow::parse(""), false), Err(Why::Off));
    // on for someone else is off for this person
    assert_eq!(admit(&agent(), Some(&person()), &Allow::parse("allow = somsri\n"), false), Err(Why::Off));
    // turned off while connected: the session ends
    let t = Instant::now();
    let (mut s, p) = connected(true, t);
    let turn = s.turn(t, 0, Some(&person()), &Allow::default());
    assert_eq!(turn.ended.as_ref().map(|e| e.0), Some(Why::TurnedOff));
    assert_eq!(p.got(), vec![FromDisplay::Ended(Why::TurnedOff)]);
    assert!(!s.busy());
}

/// On: the agent is in at its hello, no question asked, control too when it asks for it.
#[test]
fn on_it_comes_in_without_asking() {
    let t = Instant::now();
    let (s, _) = connected(true, t);
    assert!(s.bar(0).is_some_and(|b| b.control && b.who == "123 456 789"));
    let (s, _) = connected(false, t);
    assert!(s.bar(0).is_some_and(|b| !b.control));
}

/// Only the person's own program, only the agent the system installed, only while someone is logged in.
#[test]
fn wrong_uid_or_program_refused() {
    let p = person();
    assert_eq!(admit(&Peer { uid: Some(1001), ..agent() }, Some(&p), &on(), false), Err(Why::NotYours));
    assert_eq!(admit(&Peer { uid: Some(0), ..agent() }, Some(&p), &on(), false), Err(Why::NotYours), "not root either");
    assert_eq!(admit(&Peer { uid: None, ..agent() }, Some(&p), &on(), false), Err(Why::NotYours));
    assert_eq!(admit(&agent(), None, &on(), false), Err(Why::NotYours), "nobody logged in");
    for exe in [Some("/home/somchai/phai-desk-agent"), Some("/usr/bin/phai-desk-agent (deleted)"), Some("/usr/bin/phai-desk-agent2"), Some(""), None] {
        assert_eq!(admit(&Peer { uid: Some(1000), exe: exe.map(String::from) }, Some(&p), &on(), false), Err(Why::NotAgent), "{exe:?}");
    }
}

/// One session at a time.
#[test]
fn one_at_a_time() {
    let (s, _) = connected(true, Instant::now());
    assert_eq!(admit(&agent(), Some(&person()), &on(), s.busy()), Err(Why::Busy));
}

/// The bar shows while someone is connected (not before the hello, not after the end), with who and
/// since when, and หยุด where a press finds it, on every screen.
#[test]
fn the_bar_shows_while_connected() {
    let t = Instant::now();
    let p = Pipe::default();
    let mut s: Share<Pipe> = Share::default();
    assert!(s.bar(0).is_none());
    // 2025-12-21 07:05 UTC is 14:05 in Thailand (+7 h)
    s.begin(p.clone(), t, 1_766_300_700, (800, 600));
    assert!(s.bar(0).is_none(), "not before its hello");
    p.send(ToDisplay::Hello { version: VERSION, control: true, fps: 0, who: "123 456 789".into() });
    s.turn(t, 0, Some(&person()), &on());
    let b = s.bar(7 * 60).unwrap();
    assert_eq!(b.since, "14:05");
    let (state, hint) = crate::share_bar::words(&b, false);
    assert_eq!(state, "123 456 789 กำลังควบคุมเครื่องนี้");
    assert_eq!(hint, "ตั้งแต่ 14:05 · Win+Esc หยุดทันที");
    assert_eq!(crate::share_bar::words(&Bar { control: false, ..b.clone() }, true).0, "123 456 789 is seeing this screen");
    for w in [800, 1280, 3840, 460] {
        let r = crate::share_bar::stop_place(w, &b).unwrap();
        assert_eq!(crate::share_bar::hit(w, &b, r.x + r.w / 2, r.y + r.h / 2), Some(true), "หยุด at {w}");
        let a = crate::share_bar::area(w);
        assert!(a.x >= 0 && a.right() <= w.max(a.w), "whole on {w}");
        assert_eq!(crate::share_bar::hit(w, &b, a.x + 20, a.y + 4), Some(false));
        assert_eq!(crate::share_bar::hit(w, &b, a.x + 5, a.bottom() + 5), None);
    }
    s.end(Why::Stopped, t, 0);
    assert!(s.bar(0).is_none(), "gone with the session");
}

/// หยุด and Win+Esc end it at once: the program told why, every key and button it held let go, the line
/// for the log (when, how long, the helper; nothing of the screen).
#[test]
fn stop_and_hotkey_end_it_and_it_is_logged() {
    for why in [Why::Stopped, Why::Hotkey] {
        let t = Instant::now();
        let (mut s, p) = connected(true, t);
        p.send(ToDisplay::Key { code: 29, down: true });
        p.send(ToDisplay::Button { button: 1, down: true });
        let turn = s.turn(t, 0, Some(&person()), &on());
        assert_eq!(turn.inject, vec![Inject::Key { code: 29, value: 1 }, Inject::Button { code: 0x110, down: true }]);
        let end = s.end(why, t + Duration::from_secs(95), 0);
        assert!(end.redraw && !s.busy());
        assert_eq!(end.inject, vec![Inject::Key { code: 29, value: 0 }, Inject::Button { code: 0x110, down: false }], "no Ctrl left down");
        let (w, line) = end.ended.unwrap();
        assert_eq!(w, why);
        assert_eq!(line, format!("2025-12-21T07:05:00Z seconds=95 control=yes helper=\"123 456 789\" end={} dropped=0", why.word()));
        assert_eq!(p.got(), vec![FromDisplay::Ended(why)]);
        // a second stop does nothing
        assert_eq!(s.end(why, t, 0), Turn::default());
    }
    // the program's own Bye and its going away are logged too
    let t = Instant::now();
    let (mut s, p) = connected(false, t);
    p.send(ToDisplay::Bye);
    assert_eq!(s.turn(t, 0, Some(&person()), &on()).ended.map(|e| e.0), Some(Why::Gone));
    let (mut s, p) = connected(false, t);
    *p.closed.borrow_mut() = true;
    assert_eq!(s.turn(t, 0, Some(&person()), &on()).ended.map(|e| e.0), Some(Why::Gone));
    // the person logs out: their programs end, and the session with them
    let (mut s, _) = connected(false, t);
    assert_eq!(s.turn(t, 0, None, &on()).ended.map(|e| e.0), Some(Why::Logout));
}

/// Seeing only: its mouse and keys go nowhere.
#[test]
fn input_refused_without_control() {
    let t = Instant::now();
    let (mut s, p) = connected(false, t);
    p.send(ToDisplay::Move { x: 10, y: 10 });
    p.send(ToDisplay::Button { button: 1, down: true });
    p.send(ToDisplay::Key { code: 30, down: true });
    p.send(ToDisplay::Wheel { steps: 3 });
    let turn = s.turn(t, 0, Some(&person()), &on());
    assert!(turn.inject.is_empty() && turn.ended.is_none());
}

/// What a program may never do: the power keys, Ctrl+Alt+F-keys (the person's text consoles), a pointer
/// off the screen; a key let go that was never pressed is nothing; the wheel at most 10 notches.
#[test]
fn keys_never_taken() {
    let t = Instant::now();
    let (mut s, p) = connected(true, t);
    for c in [116, 142, 143, 205, 0, 249, 0x110, 0xFFFF] {
        p.send(ToDisplay::Key { code: c, down: true });
    }
    p.send(ToDisplay::Move { x: 800, y: 10 });
    p.send(ToDisplay::Move { x: 10, y: 600 });
    p.send(ToDisplay::Key { code: 30, down: false });
    let turn = s.turn(t, 0, Some(&person()), &on());
    assert!(turn.inject.is_empty(), "{:?}", turn.inject);
    p.send(ToDisplay::Key { code: 29, down: true });
    p.send(ToDisplay::Key { code: 56, down: true });
    p.send(ToDisplay::Key { code: 60, down: true });
    p.send(ToDisplay::Key { code: 30, down: true });
    p.send(ToDisplay::Key { code: 30, down: true });
    p.send(ToDisplay::Wheel { steps: -128 });
    p.send(ToDisplay::Move { x: 799, y: 599 });
    let turn = s.turn(t, 0, Some(&person()), &on());
    assert_eq!(turn.inject, vec![Inject::Key { code: 29, value: 1 }, Inject::Key { code: 56, value: 1 }, Inject::Key { code: 30, value: 1 }, Inject::Key { code: 30, value: 2 }, Inject::Wheel(-10), Inject::Move { x: 799, y: 599 }]);
}

/// The rate: updates no oftener than the frames a second (10 unless asked, at most 30), never a second
/// while the last is not taken; input past 600 a second dropped and counted.
#[test]
fn rate_is_capped() {
    let t = Instant::now();
    let (mut s, p) = connected(true, t);
    let px = vec![0xFF11_2233u32; 800 * 600];
    s.send(t, &px, 800, 600);
    let got = p.got();
    assert_eq!(got.len(), 2, "the whole screen first, then the end of the update");
    match &got[0] {
        FromDisplay::Frame { x: 0, y: 0, w: 800, h: 600, px } => assert_eq!(&px[..4], &[0x33, 0x22, 0x11, 0xFF], "B, G, R, X"),
        m => panic!("{m:?}"),
    }
    assert_eq!(got[1], FromDisplay::FrameEnd);
    s.damage(PRect::new(0, 0, 10, 10));
    s.send(t + Duration::from_secs(1), &px, 800, 600);
    assert!(p.got().is_empty(), "the last update is not taken yet");
    p.send(ToDisplay::Ack);
    s.turn(t, 0, Some(&person()), &on());
    s.send(t + Duration::from_millis(50), &px, 800, 600);
    assert!(p.got().is_empty(), "sooner than 10 a second");
    s.send(t + Duration::from_millis(100), &px, 800, 600);
    let got = p.got();
    assert!(matches!(got[0], FromDisplay::Frame { x: 0, y: 0, w: 10, h: 10, .. }) && got.len() == 2, "only what changed");
    p.send(ToDisplay::Ack);
    s.turn(t, 0, Some(&person()), &on());
    s.send(t + Duration::from_secs(5), &px, 800, 600);
    assert!(p.got().is_empty(), "nothing changed: nothing sent");
    // fps asked above the most
    let p2 = Pipe::default();
    let mut s2: Share<Pipe> = Share::default();
    s2.begin(p2.clone(), t, 0, (8, 8));
    p2.send(ToDisplay::Hello { version: VERSION, control: true, fps: 250, who: String::new() });
    s2.turn(t, 0, Some(&person()), &on());
    assert_eq!(s2.on.as_ref().unwrap().0.interval(), Duration::from_micros(1_000_000 / FPS_MAX as u64));
    // a flood of input: at most the bucket
    for k in 0..2000 {
        p.send(ToDisplay::Move { x: k % 800, y: 1 });
    }
    let turn = s.turn(t + Duration::from_secs(10), 0, Some(&person()), &on());
    assert_eq!(turn.inject.len(), INPUT_PER_SECOND as usize);
    assert_eq!(s.on.as_ref().unwrap().0.dropped, 2000 - INPUT_PER_SECOND as u64);
}

/// The screen resized: its size said, then all of it.
#[test]
fn resize_sends_the_size_then_all() {
    let t = Instant::now();
    let (mut s, p) = connected(false, t);
    let px = vec![0u32; 1024 * 768];
    s.send(t, &px[..800 * 600], 800, 600);
    p.got();
    p.send(ToDisplay::Ack);
    s.turn(t, 0, Some(&person()), &on());
    s.send(t + Duration::from_secs(1), &px, 1024, 768);
    let got = p.got();
    assert_eq!(got[0], FromDisplay::Size { w: 1024, h: 768 });
    assert!(matches!(got[1], FromDisplay::Frame { w: 1024, h: 768, .. }));
}

/// What the wire does not have ends the session: bytes not a message, a length past the limit, a hello
/// twice, anything before the hello, another version, no hello in 5 s, a reader that would grow forever.
#[test]
fn bad_messages_end_it() {
    let t = Instant::now();
    let fresh = || {
        let p = Pipe::default();
        let mut s: Share<Pipe> = Share::default();
        s.begin(p.clone(), t, 0, (800, 600));
        (s, p)
    };
    let cases: Vec<(Vec<u8>, Why)> = vec![
        (vec![1, 0, 0, 0, 0x99], Why::Bad),
        (vec![0, 0, 0, 0], Why::Bad),
        (vec![0xFF, 0xFF, 0xFF, 0x7F, 1], Why::Bad),
        (ToDisplay::Move { x: 1, y: 1 }.encode(), Why::Bad),
        (ToDisplay::Hello { version: 9, control: true, fps: 0, who: String::new() }.encode(), Why::Version),
        ([ToDisplay::Hello { version: VERSION, control: true, fps: 0, who: String::new() }.encode(), ToDisplay::Hello { version: VERSION, control: true, fps: 0, who: String::new() }.encode()].concat(), Why::Bad),
        (vec![3, 0, 0, 0, 3, 9, 1], Why::Bad),
        (vec![3, 0, 0, 0, 3, 1, 7], Why::Bad),
    ];
    for (bytes, why) in cases {
        let (mut s, p) = fresh();
        p.send_raw(&bytes);
        let turn = s.turn(t, 0, Some(&person()), &on());
        assert_eq!(turn.ended.map(|e| e.0), Some(why), "{bytes:?}");
        assert!(!s.busy());
    }
    let (mut s, _) = fresh();
    assert!(s.turn(t + Duration::from_secs(4), 0, Some(&person()), &on()).ended.is_none());
    assert_eq!(s.turn(t + Duration::from_secs(HELLO_SECONDS), 0, Some(&person()), &on()).ended.map(|e| e.0), Some(Why::Silent));
    // half a message waits for the rest; a whole buffer of halves is not kept forever
    let (mut s, p) = fresh();
    p.send_raw(&ToDisplay::Hello { version: VERSION, control: true, fps: 0, who: "x".into() }.encode()[..5]);
    assert!(s.turn(t, 0, Some(&person()), &on()).ended.is_none());
}

/// Damage stays small however much changes: rectangles that touch joined, past 16 all in one.
#[test]
fn damage_is_bounded() {
    let mut d = Damage::default();
    d.add(PRect::new(0, 0, 10, 10));
    d.add(PRect::new(5, 5, 10, 10));
    d.add(PRect::new(100, 100, 0, 5));
    assert_eq!(d.take(), vec![PRect::new(0, 0, 15, 15)]);
    for k in 0..10_000u32 {
        d.add(PRect::new((k % 100) * 40, (k / 100) * 40, 4, 4));
        assert!(d.rects.len() <= MAX_RECTS);
    }
    assert_eq!(PRect::new(790, 590, 50, 50).clip(800, 600), PRect::new(790, 590, 10, 10));
    assert!(PRect::new(900, 0, 50, 50).clip(800, 600).is_empty());
}

/// The switch's file: one line a person, each once, written back as read.
#[test]
fn the_switch_file() {
    let a = Allow::parse("# x\nallow = somchai\nallow=somsri\nallow = somchai\nallow =\nother = 1\n");
    assert_eq!(a.people, vec!["somchai", "somsri"]);
    assert_eq!(Allow::parse(&a.to_text()), a);
    let mut a = a;
    a.set("somchai", false);
    assert!(!a.allows("somchai") && a.allows("somsri") && !a.allows(""));
    a.set("somchai", true);
    a.set("somchai", true);
    assert_eq!(a.people.len(), 2);
}

/// The helper's ID is drawn and logged as plain words: no control characters, no direction overrides,
/// not too long.
#[test]
fn the_helper_s_id_is_cleaned() {
    assert_eq!(clean_who("  123 456 789 \n"), "123 456 789");
    assert_eq!(clean_who("ช่าง\u{202E}ทดสอบ\u{2066}\u{0007}"), "ช่างทดสอบ");
    assert_eq!(clean_who(&"ก".repeat(500)).chars().count(), WHO_MAX);
    let mut b = ToDisplay::Hello { version: VERSION, control: false, fps: 0, who: "ID\u{202E}1".into() }.encode();
    assert_eq!(ToDisplay::take(&mut b), Ok(Some(ToDisplay::Hello { version: VERSION, control: false, fps: 0, who: "ID1".into() })));
}

/// Every message both ways reads back as written.
#[test]
fn the_wire_reads_back() {
    for m in [ToDisplay::Move { x: 7, y: 9 }, ToDisplay::Button { button: 3, down: false }, ToDisplay::Wheel { steps: -2 }, ToDisplay::Key { code: 30, down: true }, ToDisplay::Ack, ToDisplay::Bye] {
        let mut b = m.encode();
        b.extend([1, 0]);
        assert_eq!(ToDisplay::take(&mut b), Ok(Some(m)));
        assert_eq!(b, vec![1, 0], "only its own bytes taken");
    }
    for m in [FromDisplay::Granted { control: true, w: 1, h: 2, format: XRGB8888 }, FromDisplay::Denied(Why::Off), FromDisplay::FrameEnd, FromDisplay::Size { w: 3, h: 4 }, FromDisplay::Ended(Why::Hotkey), FromDisplay::Frame { x: 1, y: 2, w: 1, h: 1, px: vec![1, 2, 3, 4] }] {
        let mut b = m.encode();
        assert_eq!(FromDisplay::take(&mut b), Ok(Some(m)));
    }
    let mut lie = FromDisplay::Frame { x: 0, y: 0, w: 2, h: 2, px: vec![0; 4] }.encode();
    assert_eq!(FromDisplay::take(&mut lie), Err(Why::Bad), "a size that disagrees with its pixels");
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(civil(20_443), (2025, 12, 21));
    assert_eq!(civil(-1), (1969, 12, 31));
}

/// รีโมทไผ่'s agent starts at sign-in (phai-desk a997fbd): the root's file share lets in, only when it is on the
/// disk, never from the live CD; nothing else is started in its place.
#[test]
fn the_agent_starts_at_sign_in_from_its_one_file() {
    assert_eq!(agent_at_sign_in(false, |p| p == "/usr/bin/phai-desk-agent"), Some("/usr/bin/phai-desk-agent"));
    assert_eq!(agent_at_sign_in(true, |_| true), None, "not on the live CD");
    assert_eq!(agent_at_sign_in(false, |_| false), None, "not installed: nothing started");
    assert_eq!(agent_at_sign_in(false, |p| p == "/home/x/phai-desk-agent"), None, "only the file share lets in");
}
