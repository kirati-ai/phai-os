//! phai-x11, the window manager and clipboard phai-display has for Xwayland, against this server:
//! what it needs of an X server it finds here, unchanged.

use phai_x11::proto::{cw, mask};
use phai_x11::{Clip, ClipEvent, Conn, Event, Reply, Selection, Wm, WmEvent, XEvent};
use phai_xserver::{input::Said, Server};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Bytes = Arc<Mutex<VecDeque<u8>>>;

enum Do {
    New(Bytes, Sender<usize>),
    From(usize, Vec<u8>),
    With(Box<dyn FnOnce(&mut Server) + Send>),
}

/// A client's end: what it writes goes to the server's thread, what is there for it is read.
struct End(Sender<Do>, usize, Bytes);

impl Read for End {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let mut q = self.2.lock().unwrap();
        if q.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = b.len().min(q.len());
        q.drain(..n).zip(b).for_each(|(v, b)| *b = v);
        Ok(n)
    }
}

impl Write for End {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.send(Do::From(self.1, b.to_vec())).map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The server on a thread of its own.
fn start() -> Sender<Do> {
    let (tx, rx) = channel::<Do>();
    std::thread::spawn(move || {
        let mut s = Server::new(1280, 720, (338, 190));
        s.fonts.without_system();
        let mut ends: Vec<(usize, Bytes)> = vec![];
        let began = Instant::now();
        while let Ok(d) = rx.recv() {
            s.time(began.elapsed().as_millis() as u32 + 1);
            match d {
                Do::New(q, back) => {
                    let k = s.connect().expect("room");
                    ends.push((k, q));
                    let _ = back.send(k);
                }
                Do::From(k, b) => s.feed(k, &b, vec![]),
                Do::With(f) => f(&mut s),
            }
            loop {
                s.run(|_| true);
                for (k, q) in &ends {
                    let b = s.out(*k).to_vec();
                    s.wrote(*k, b.len());
                    q.lock().unwrap().extend(b);
                }
                if !s.busy() {
                    break;
                }
            }
            assert!(s.dead().is_empty(), "{:?}", s.dead());
        }
    });
    tx
}

fn connect(tx: &Sender<Do>) -> Conn {
    let (q, (b, r)) = (Bytes::default(), channel());
    tx.send(Do::New(q.clone(), b)).unwrap();
    Conn::setup(End(tx.clone(), r.recv().unwrap(), q)).expect("setup")
}

/// Something asked of the server itself, and its answer.
fn with<T: Send + 'static>(tx: &Sender<Do>, f: impl FnOnce(&mut Server) -> T + Send + 'static) -> T {
    let (b, r) = channel();
    tx.send(Do::With(Box::new(move |s| {
        let _ = b.send(f(s));
    })))
    .unwrap();
    r.recv().unwrap()
}

fn atom(c: &mut Conn, n: &str) -> u32 {
    let seq = c.intern_atom(false, n);
    let e = c.roundtrip(seq).expect("atom");
    e.iter().find_map(|e| match e {
        Event::Reply { seq: s, reply: Reply::Atom(a) } if *s == seq => Some(*a),
        _ => None,
    }).expect("atom")
}

/// The window manager worked until `until` says so.
fn wm_until(wm: &mut Wm, c: &mut Conn, log: &mut Vec<WmEvent>, mut until: impl FnMut(&[WmEvent]) -> bool) {
    let start = Instant::now();
    while !until(log) {
        assert!(start.elapsed() < Duration::from_secs(5), "{log:?}");
        for e in c.read_events().expect("read") {
            assert!(!matches!(e, Event::Error(_)), "{e:?}");
            log.extend(wm.handle(c, &e));
        }
        c.flush().expect("flush");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_window_manager() {
    let tx = start();
    let mut m = connect(&tx);
    let mut wm = Wm::new(&mut m).expect("the window manager");
    m.flush().unwrap();
    let mut log = vec![];
    let mut a = connect(&tx);
    let name = atom(&mut a, "_NET_WM_NAME");
    let utf8 = atom(&mut a, "UTF8_STRING");
    let (root, depth, visual) = (a.root(), a.info().root_depth, a.info().root_visual);
    let win = a.new_id().unwrap();
    a.create_window(depth, win, root, 10, 20, 300, 200, 0, 1, visual, &[(cw::BACK_PIXEL, 0x2E7D32), (cw::EVENT_MASK, mask::STRUCTURE_NOTIFY | mask::FOCUS_CHANGE | mask::KEY_PRESS)]);
    a.change_property(win, name, utf8, 8, "ทดลอง".as_bytes());
    a.change_property(win, 67, 31, 8, b"try\0Try\0");
    a.map_window(win);
    a.flush().unwrap();
    // asked for through the manager, mapped by it, its name and class known
    wm_until(&mut wm, &mut m, &mut log, |l| l.iter().any(|e| matches!(e, WmEvent::Title { title, .. } if title == "ทดลอง")) && l.iter().any(|e| matches!(e, WmEvent::Class { class, .. } if class == "Try")));
    let shown = Instant::now();
    while !with(&tx, move |s| s.tops.get(&win).is_some_and(|t| t.shown)) {
        assert!(shown.elapsed() < Duration::from_secs(5));
        wm_until(&mut wm, &mut m, &mut log, {
            let mut n = 0;
            move |_| {
                n += 1;
                n > 2
            }
        });
    }
    // which surface shows it
    with(&tx, move |s| s.surface_told(win, 77));
    let mut n = 0;
    while wm.surface_of(win) != Some(77) {
        n += 1;
        assert!(n < 500);
        for e in m.read_events().unwrap() {
            log.extend(wm.handle(&mut m, &e));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    // sized and given the keyboard by the manager; a key goes there
    wm.configure(&mut m, win, 0, 30, 640, 400);
    wm.focus(&mut m, Some(win));
    m.flush().unwrap();
    let start = Instant::now();
    let (mut size, mut focus, mut key, mut said) = (false, false, false, false);
    while !(size && focus && key) {
        assert!(start.elapsed() < Duration::from_secs(5), "{size} {focus} {key}");
        for e in a.read_events().unwrap() {
            match e {
                Event::X { ev: XEvent::ConfigureNotify { window, w: 640, h: 400, .. }, .. } if window == win => size = true,
                Event::X { ev: XEvent::FocusIn { window, .. }, .. } if window == win => focus = true,
                Event::X { ev: XEvent::Other { code: 2, raw }, .. } => key = raw[1] == 38,
                Event::Error(e) => panic!("{e:?}"),
                _ => {}
            }
        }
        if focus && !std::mem::replace(&mut said, focus) {
            with(&tx, |s| s.say(Said::Key(38, true, false)));
        }
        for e in m.read_events().unwrap() {
            log.extend(wm.handle(&mut m, &e));
        }
        m.flush().unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(with(&tx, move |s| (s.tops[&win].pic.borrow().w, s.tops[&win].pic.borrow().get(630, 390))), (640, 0x2E7D32));
    a.destroy_window(win);
    a.flush().unwrap();
    wm_until(&mut wm, &mut m, &mut log, |l| l.iter().any(|e| matches!(e, WmEvent::Destroy { .. })));
}

#[test]
fn the_clipboard() {
    let tx = start();
    let mut m = connect(&tx);
    let wm = Wm::new(&mut m).expect("the window manager");
    let mut here = Clip::new(&mut m, &wm).expect("clip");
    let mut a = connect(&tx);
    let root = a.root();
    let mut there = Clip::with_parent(&mut a, root).expect("clip");
    let mime = "text/plain;charset=utf-8".to_string();
    // a long text, past what one property carries, and in Thai
    let text = "คัดลอกและวาง ".repeat(60_000);
    let turn = |here: &mut Clip, m: &mut Conn, there: &mut Clip, a: &mut Conn| -> (Vec<ClipEvent>, Vec<ClipEvent>) {
        let mut out = (vec![], vec![]);
        for (k, c, o) in [(here, m, &mut out.0), (there, a, &mut out.1)] {
            for e in c.read_events().expect("read") {
                o.extend(k.handle(c, &e));
            }
            o.extend(k.tick(c, Instant::now()));
            c.flush().expect("flush");
        }
        std::thread::sleep(Duration::from_millis(1));
        out
    };
    for back in [false, true] {
        let start = Instant::now();
        // the other side copies; this side hears of it, asks, and gets it all
        let (mut asked, mut got) = (false, None);
        if back {
            here.offer(&mut m, Selection::Clipboard, &[mime.clone()]);
        } else {
            there.offer(&mut a, Selection::Clipboard, &[mime.clone()]);
        }
        while got.is_none() {
            assert!(start.elapsed() < Duration::from_secs(20), "back {back}, asked {asked}");
            let (h, t) = turn(&mut here, &mut m, &mut there, &mut a);
            let (mine, theirs) = if back { (t, h) } else { (h, t) };
            for e in theirs {
                if let ClipEvent::Wanted { request_id, .. } = e {
                    let (k, c) = if back { (&mut here, &mut m) } else { (&mut there, &mut a) };
                    k.answer(c, request_id, text.clone().into_bytes());
                }
            }
            for e in mine {
                if let ClipEvent::Data { bytes, .. } = e {
                    got = Some(bytes);
                }
            }
            let (k, c) = if back { (&mut there, &mut a) } else { (&mut here, &mut m) };
            if !asked && k.ready() && k.x_owner(Selection::Clipboard).is_some() && !k.owns(Selection::Clipboard) {
                asked = true;
                k.fetch(c, Selection::Clipboard, &mime);
            }
        }
        assert!(got.unwrap() == text.as_bytes(), "back {back}");
    }
}
