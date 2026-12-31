//! The server spoken to in its own bytes, no sockets: windows, drawing, input, selections, and a
//! long random test of everything a client can send (`PHAI_FUZZ_ROUNDS` makes it longer).

use crate::input::Said;
use crate::server::*;
use crate::wire::Wr;

/// A client's bytes made and read back.
struct Cl {
    c: usize,
    base: u32,
    seq: u16,
}

fn req(op: u8, data: u8, body: Wr) -> Vec<u8> {
    let b = body.pad().0;
    let mut v = vec![op, data];
    v.extend(((b.len() / 4 + 1) as u16).to_le_bytes());
    v.extend(b);
    v
}

fn w() -> Wr {
    Wr::default()
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn server() -> Server {
    let mut s = Server::new(800, 600, (211, 158));
    s.keymap(&phai_input::xkb::keymap(&phai_input::KEDMANEE));
    s
}

impl Cl {
    fn new(s: &mut Server) -> Cl {
        let c = s.connect().expect("room");
        s.feed(c, b"l\0\x0b\0\0\0\0\0\0\0\0\0", vec![]);
        s.run(|_| true);
        let b = s.out(c).to_vec();
        s.wrote(c, b.len());
        assert_eq!((b[0], u16_at(&b, 6) as usize * 4 + 8), (1, b.len()));
        Cl { c, base: u32_at(&b, 12), seq: 0 }
    }
    fn id(&self, n: u32) -> u32 {
        self.base | n
    }
    fn ask(&mut self, s: &mut Server, op: u8, data: u8, b: Wr) {
        self.seq = self.seq.wrapping_add(1);
        s.feed(self.c, &req(op, data, b), vec![]);
        s.run(|_| true);
    }
    /// What came: replies, events and errors, each whole.
    fn read(&mut self, s: &mut Server) -> Vec<Vec<u8>> {
        let b = s.out(self.c).to_vec();
        s.wrote(self.c, b.len());
        let (mut at, mut v) = (0, vec![]);
        while at < b.len() {
            let n = 32 + if b[at] == 1 || b[at] & 0x7f == 35 { u32_at(&b, at + 4) as usize * 4 } else { 0 };
            v.push(b[at..at + n].to_vec());
            at += n;
        }
        v
    }
    /// A request with a reply, and nothing else said meanwhile.
    fn get(&mut self, s: &mut Server, op: u8, data: u8, b: Wr) -> Vec<u8> {
        self.read(s);
        self.ask(s, op, data, b);
        let v = self.read(s);
        assert_eq!((v.len(), v[0][0], u16_at(&v[0], 2)), (1, 1, self.seq), "{v:?}");
        v.into_iter().next().unwrap()
    }
    fn error(&mut self, s: &mut Server, op: u8, data: u8, b: Wr) -> u8 {
        self.read(s);
        self.ask(s, op, data, b);
        let v = self.read(s);
        assert!(v.len() == 1 && v[0][0] == 0 && u16_at(&v[0], 2) == self.seq, "{v:?}");
        v[0][1]
    }
    /// No errors so far; the events, by number.
    fn events(&mut self, s: &mut Server) -> Vec<u8> {
        self.read(s).iter().map(|e| {
            assert!(e[0] > 1, "{e:?}");
            e[0]
        }).collect()
    }
    fn window(&mut self, s: &mut Server, n: u32, parent: u32, at: (i32, i32, u16, u16), bg: u32, mask: u32) -> u32 {
        let id = self.id(n);
        self.ask(s, 1, 0, w().u32(id).u32(parent).i16(at.0).i16(at.1).u16(at.2).u16(at.3).u16(0).u16(1).u32(0).u32(2 | 1 << 11).u32(bg).u32(mask));
        id
    }
    fn pixel(&mut self, s: &mut Server, d: u32, x: i32, y: i32) -> u32 {
        let r = self.get(s, 73, 2, w().u32(d).i16(x).i16(y).u16(1).u16(1).u32(u32::MAX));
        u32_at(&r, 32)
    }
}

#[test]
fn connecting_and_what_is_refused() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let r = a.get(&mut s, 16, 0, w().u16(4).u16(0).bytes(b"ABCD"));
    assert_eq!((u32_at(&r, 8) > 68, a.get(&mut s, 17, 0, w().u32(39))[32..39].to_vec()), (true, b"WM_NAME".to_vec()));
    // ids: another's, one in use, a window that is not there
    assert_eq!(a.error(&mut s, 53, 24, w().u32(0x60_0001).u32(ROOT).u16(1).u16(1)), 14);
    a.ask(&mut s, 53, 24, w().u32(a.id(1)).u32(ROOT).u16(4).u16(4));
    assert_eq!(a.error(&mut s, 53, 24, w().u32(a.id(1)).u32(ROOT).u16(1).u16(1)), 14);
    assert_eq!(a.error(&mut s, 8, 0, w().u32(a.id(9))), 3);
    assert_eq!(a.error(&mut s, 200, 0, w()), 1);
    // a picture past the limit
    assert_eq!(a.error(&mut s, 53, 24, w().u32(a.id(2)).u32(ROOT).u16(30000).u16(30000)), 11);
    // the other byte order, a request of no length
    let b = s.connect().unwrap();
    s.feed(b, b"B\0\0\x0b\0\0\0\0\0\0\0\0", vec![]);
    s.feed(a.c, &[127, 0, 0, 0], vec![]);
    s.run(|_| true);
    let mut dead: Vec<usize> = s.dead().iter().map(|d| d.0).collect();
    dead.sort();
    assert_eq!(dead, [a.c, b]);
    s.gone(a.c);
    s.gone(b);
    assert!(s.res.len() == 1 && s.windows.len() == 1 && s.dead().is_empty());
    // no more than there is room for
    let n = std::iter::from_fn(|| s.connect()).count();
    assert_eq!(n, MOST_CLIENTS);
}

#[test]
fn windows_and_what_is_seen() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let top = a.window(&mut s, 1, ROOT, (100, 50, 200, 100), 0x112233, 0x8000 | 1 << 17);
    let kid = a.window(&mut s, 2, top, (10, 10, 50, 50), 0xff0000, 0x8000);
    let over = a.window(&mut s, 3, top, (30, 30, 50, 50), 0x00ff00, 0x8000);
    for i in [kid, over, top] {
        a.ask(&mut s, 8, 0, w().u32(i));
    }
    let e = a.events(&mut s);
    // mapped, and what is seen of each told: the outer window in 8 pieces round the two inside it, 2 and 1
    assert_eq!((e.iter().filter(|e| **e == 19).count(), e.iter().filter(|e| **e == 12).count()), (1, 11), "{e:?}");
    assert_eq!((a.pixel(&mut s, top, 5, 5), a.pixel(&mut s, top, 15, 15), a.pixel(&mut s, top, 35, 35)), (0x112233, 0xff0000, 0x00ff00));
    // the one under is drawn on only where it is seen
    let gc = a.id(9);
    a.ask(&mut s, 55, 0, w().u32(gc).u32(top).u32(4).u32(0x0000ff));
    a.ask(&mut s, 70, 0, w().u32(kid).u32(gc).i16(0).i16(0).u16(50).u16(50));
    assert_eq!((a.pixel(&mut s, top, 15, 15), a.pixel(&mut s, top, 35, 35)), (0x0000ff, 0x00ff00));
    assert_eq!(a.events(&mut s), []);
    // moved away: its picture goes with it, what was under is exposed
    a.ask(&mut s, 12, 0, w().u32(over).u16(1).u16(0).u32(100));
    assert_eq!((a.pixel(&mut s, top, 105, 35), a.pixel(&mut s, top, 35, 35)), (0x00ff00, 0xff0000));
    a.read(&mut s);
    a.ask(&mut s, 12, 0, w().u32(over).u16(1).u16(0).u32(30));
    a.ask(&mut s, 12, 0, w().u32(over).u16(1).u16(0).u32(100));
    assert!(a.events(&mut s).iter().all(|e| *e == 12));
    // what the desktop shows: a picture of the top window alone
    assert_eq!((s.tops.len(), s.tops[&top].pic.borrow().w, s.tops[&top].shown), (1, 200, true));
    a.ask(&mut s, 4, 0, w().u32(top));
    assert_eq!((s.tops.len(), s.windows.len()), (0, 1));
    assert_eq!(a.events(&mut s), [18, 17]);
}

#[test]
fn text_in_thai_and_english() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let (p, gc, f) = (a.id(1), a.id(2), a.id(3));
    a.ask(&mut s, 53, 24, w().u32(p).u32(ROOT).u16(200).u16(30));
    a.ask(&mut s, 45, 0, w().u32(f).u16(5).u16(0).bytes(b"fixed"));
    a.ask(&mut s, 55, 0, w().u32(gc).u32(p).u32(4 | 1 << 14).u32(0xffffff).u32(f));
    a.ask(&mut s, 76, 5, w().u32(p).u32(gc).i16(5).i16(20).bytes(b"Hello"));
    let r = a.get(&mut s, 73, 2, w().u32(p).i16(0).i16(0).u16(200).u16(30).u32(u32::MAX));
    if std::env::var("PHAI_SHOW").is_ok() {
        r[32..].chunks(800).for_each(|l| println!("{}", l[..200].chunks(4).map(|c| b" .:-=+*#%@"[c[0] as usize / 26] as char).collect::<String>()));
    }
    // ink where the letters are, and nowhere else
    let ink = |x0: usize, x1: usize| r[32..].chunks(800).map(|l| l[x0 * 4..x1 * 4].iter().map(|c| *c as u32).sum::<u32>()).sum::<u32>() / 3 / 255;
    assert!((25..90).contains(&ink(5, 35)) && ink(0, 5) + ink(36, 200) == 0, "{} {}", ink(5, 35), ink(36, 200));
    let r = a.get(&mut s, 48, 1, w().u32(f).u16(u16::from_be_bytes([0, b'H'])).u16(0));
    assert!(u32_at(&r, 16) > 0);
}

#[test]
fn keys_pointer_and_grabs() {
    let mut s = server();
    let (mut a, mut b) = (Cl::new(&mut s), Cl::new(&mut s));
    let all = 1 | 2 | 4 | 8 | 0x10 | 0x20 | 0x40 | 1 << 21;
    let top = a.window(&mut s, 1, ROOT, (100, 50, 200, 100), 0, all);
    let kid = a.window(&mut s, 2, top, (10, 10, 50, 50), 0, 0x30);
    a.ask(&mut s, 8, 0, w().u32(kid));
    a.ask(&mut s, 8, 0, w().u32(top));
    a.read(&mut s);
    s.say(Said::Over(top, 5, 5));
    assert_eq!(a.events(&mut s), [7, 6]);
    // into the one inside: left by the outer, entered by the inner; motion goes to who asks
    s.say(Said::Over(top, 20, 20));
    let e = a.read(&mut s);
    assert_eq!(e.iter().map(|e| (e[0], u32_at(e, 12))).collect::<Vec<_>>(), [(8, top), (7, kid), (6, top)]);
    assert_eq!((u32_at(&e[2], 16), u16_at(&e[2], 20), u16_at(&e[2], 24)), (kid, 120, 20));
    // pressed: held by who took it until it is let go, wherever the pointer goes
    s.say(Said::Button(1, true));
    s.say(Said::Over(top, 500, 500));
    s.say(Said::Button(1, false));
    let e = a.read(&mut s);
    let kinds: Vec<u8> = e.iter().map(|e| e[0]).filter(|k| ![7, 8].contains(k)).collect();
    assert_eq!(kinds, [4, 6, 5]);
    assert_eq!(u16_at(&e[e.iter().position(|e| e[0] == 6).unwrap()], 28), 0x100);
    // keys go where the focus is
    s.say(Said::Key(38, true, false));
    s.say(Said::Key(38, false, false));
    assert_eq!(a.events(&mut s), []);
    a.ask(&mut s, 42, 1, w().u32(top).u32(0));
    s.modifiers(1, 0, 0, 1);
    s.say(Said::Key(38, true, false));
    let e = a.read(&mut s);
    assert_eq!((e[0][0], e[1][0], e[1][1], u16_at(&e[1], 28)), (9, 2, 38, 1 | 1 << 13));
    // held down it repeats, after a while and at a pace
    let now = s.now;
    s.time(now + 399);
    s.repeat();
    assert_eq!(a.events(&mut s), []);
    s.time(now + 402);
    assert_eq!(s.repeat(), Some(now + 433));
    assert_eq!(a.events(&mut s), [3, 2]);
    s.say(Said::Key(38, false, false));
    s.time(now + 5000);
    assert_eq!((s.repeat(), a.events(&mut s)), (None, vec![3]));
    // another program's keyboard grab, and a key asked for beforehand
    let other = b.window(&mut s, 1, ROOT, (0, 0, 10, 10), 0, 0);
    b.ask(&mut s, 8, 0, w().u32(other));
    assert_eq!(b.get(&mut s, 31, 0, w().u32(other).u32(0).u8(1).u8(1).u16(0))[1], 0);
    a.read(&mut s);
    s.say(Said::Key(40, true, false));
    s.say(Said::Key(40, false, false));
    assert_eq!((a.events(&mut s), b.events(&mut s)), (vec![], vec![2, 3]));
    b.ask(&mut s, 32, 0, w().u32(0));
    b.ask(&mut s, 33, 0, w().u32(ROOT).u16(0x8000).u8(41).u8(1).u8(1).zeros(3));
    s.say(Said::Key(41, true, false));
    s.say(Said::Key(41, false, false));
    s.say(Said::Key(40, true, false));
    let (e, f) = (a.events(&mut s), b.events(&mut s));
    assert_eq!((e.iter().filter(|e| [2, 3].contains(*e)).count(), f), (1, vec![2, 3]));
    s.say(Said::Key(40, false, false));
    // a button held back and given on (what a window manager does to a click)
    b.ask(&mut s, 28, 0, w().u32(ROOT).u16(4).u8(0).u8(1).u32(0).u32(0).u8(1).u8(0).u16(0x8000));
    s.say(Said::Over(top, 5, 5));
    a.read(&mut s);
    s.say(Said::Button(1, true));
    s.say(Said::Button(1, false));
    assert_eq!((a.events(&mut s).contains(&4), b.events(&mut s)), (false, vec![4]));
    b.ask(&mut s, 35, 2, w().u32(0));
    let e = a.events(&mut s);
    assert!(e.contains(&4) && e.contains(&5) && s.input.pointer.is_none(), "{e:?}");
    // the program that holds goes: nothing is held any more
    b.ask(&mut s, 31, 0, w().u32(other).u32(0).u8(0).u8(0).u16(0));
    s.gone(b.c);
    a.read(&mut s);
    s.say(Said::Key(40, true, false));
    assert!(a.events(&mut s).contains(&2));
}

#[test]
fn xinput_2_and_xkb() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let top = a.window(&mut s, 1, ROOT, (100, 50, 200, 100), 0, 0x7f);
    a.ask(&mut s, 8, 0, w().u32(top));
    let xi = a.get(&mut s, 98, 0, w().u16(15).u16(0).bytes(b"XInputExtension"))[9];
    assert_eq!(u16_at(&a.get(&mut s, xi, 47, w().u16(2).u16(4)), 10), 2);
    let r = a.get(&mut s, xi, 48, w().u16(0).u16(0));
    assert_eq!(u16_at(&r, 8), 4);
    a.ask(&mut s, xi, 46, w().u32(top).u16(1).u16(0).u16(1).u16(1).u32(0x7c));
    a.read(&mut s);
    s.say(Said::Over(top, 5, 6));
    s.say(Said::Button(1, true));
    let e = a.read(&mut s);
    // XInput 2's events in place of the core's, not beside them
    let v: Vec<(u8, u16)> = e.iter().map(|e| (e[0], if e[0] == 35 { u16_at(e, 8) } else { 0 })).collect();
    assert_eq!(v, [(7, 0), (35, 6), (35, 4)]);
    assert_eq!((u32_at(&e[2], 16), u32_at(&e[2], 40) >> 16, u32_at(&e[2], 44) >> 16), (1, 5, 6));
    s.say(Said::Button(1, false));
    a.read(&mut s);
    let kb = a.get(&mut s, 98, 0, w().u16(9).u16(0).bytes(b"XKEYBOARD"))[9];
    let r = a.get(&mut s, kb, 8, w().u16(0x100).u16(0xff).zeros(20));
    let (types, syms, acts, mods, vmods) = (r[15] as usize, u16_at(&r, 18) as usize, u16_at(&r, 22) as usize, r[33] as usize, r[36] as usize);
    // its length is what its fields say
    let maps: usize = s.xkb.map.types.iter().map(|t| t.map.len()).sum();
    let want = types * 8 + maps * 8 + 248 * 8 + syms * 4 + 248 + acts * 8 + 4 + (mods * 2).div_ceil(4) * 4 + vmods * 4;
    assert_eq!(r.len(), 40 + want);
    let r = a.get(&mut s, kb, 17, w().u16(0x100).u16(0).u32(0x3fff));
    assert!(r.len() > 1000);
    // Qt's question for the core keyboard
    let r = a.get(&mut s, kb, 24, w().u16(0x100).u16(0).bytes(&[0, 0, 0, 0]).u16(0x300).u16(0x400));
    assert_eq!((r[1], r.len()), (3, 36));
    // the group told when it changes
    a.ask(&mut s, kb, 1, w().u16(0x100).u16(4).u16(0).u16(4).u16(0).u16(0));
    s.modifiers(0, 0, 0, 1);
    let e = a.read(&mut s);
    assert_eq!((e.len(), e[0][1], e[0][13]), (1, 2, 1));
}

#[test]
fn selections_and_properties() {
    let mut s = server();
    let (mut a, mut b) = (Cl::new(&mut s), Cl::new(&mut s));
    let (x, y) = (a.window(&mut s, 1, ROOT, (0, 0, 9, 9), 0, 0), b.window(&mut s, 1, ROOT, (0, 0, 9, 9), 0, 1 << 22));
    let fixes = b.get(&mut s, 98, 0, w().u16(6).u16(0).bytes(b"XFIXES"))[9];
    b.ask(&mut s, fixes, 2, w().u32(y).u32(1).u32(7));
    a.ask(&mut s, 22, 0, w().u32(x).u32(1).u32(0));
    assert_eq!(b.events(&mut s), [65]);
    b.ask(&mut s, 24, 0, w().u32(y).u32(1).u32(31).u32(9).u32(0));
    let e = a.read(&mut s);
    assert_eq!((e[0][0], u32_at(&e[0], 8), u32_at(&e[0], 12), u32_at(&e[0], 16)), (30, x, y, 1));
    a.ask(&mut s, 18, 0, w().u32(y).u32(9).u32(31).u8(8).zeros(3).u32(5).bytes(b"hello"));
    a.ask(&mut s, 25, 0, w().u32(y).u32(0).bytes(&[31, 0, 0, 0]).u32(0).u32(y).u32(1).u32(31).u32(9).zeros(8));
    let e = b.read(&mut s);
    assert_eq!(e.iter().map(|e| e[0]).collect::<Vec<_>>(), [28, 31 | 0x80]);
    // read a piece at a time, it stays until the last is read
    b.ask(&mut s, 20, 1, w().u32(y).u32(9).u32(0).u32(0).u32(1));
    b.ask(&mut s, 20, 1, w().u32(y).u32(9).u32(0).u32(1).u32(100));
    let e = b.read(&mut s);
    assert_eq!((&e[0][32..36], u32_at(&e[0], 12), e[1][32], e[2][0], e[2][16]), (&b"hell"[..], 1, b'o', 28, 1));
    s.gone(a.c);
    assert_eq!(b.events(&mut s), [65]);
    assert_eq!(u32_at(&b.get(&mut s, 23, 0, w().u32(1)), 8), 0);
}

#[test]
fn pictures_with_alpha() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let r = a.get(&mut s, 98, 0, w().u16(6).u16(0).bytes(b"RENDER"))[9];
    let f = a.get(&mut s, r, 1, w());
    assert_eq!((u32_at(&f, 8), f.len()), (4, 32 + 4 * 28 + 8 + 4 * 8 + 2 * 8 + 4));
    let (p, pic, set) = (a.id(1), a.id(2), a.id(3));
    a.ask(&mut s, 53, 24, w().u32(p).u32(ROOT).u16(40).u16(20));
    a.ask(&mut s, r, 4, w().u32(pic).u32(p).u32(0x62).u32(0));
    a.ask(&mut s, r, 26, w().u8(1).zeros(3).u32(pic).u16(0).u16(0).u16(0xffff).u16(0xffff).i16(0).i16(0).u16(40).u16(20));
    let red = a.id(4);
    a.ask(&mut s, r, 33, w().u32(red).u16(0x8080).u16(0).u16(0).u16(0x8080));
    a.ask(&mut s, r, 8, w().u8(3).zeros(3).u32(red).u32(0).u32(pic).zeros(8).i16(10).i16(0).u16(10).u16(10));
    assert_eq!((a.pixel(&mut s, p, 5, 5), a.pixel(&mut s, p, 15, 5), a.pixel(&mut s, p, 25, 5)), (0xff, 0x80007f, 0xff));
    // a glyph of our own, 3 by 2, put twice
    a.ask(&mut s, r, 17, w().u32(set).u32(0x61));
    a.ask(&mut s, r, 20, w().u32(set).u32(1).u32(65).u16(3).u16(2).i16(0).i16(2).i16(4).i16(0).bytes(&[255, 0, 255, 0, 0, 255, 0, 0]));
    a.ask(&mut s, r, 23, w().u8(3).zeros(3).u32(red).u32(pic).u32(0x61).u32(set).zeros(4).u8(2).zeros(3).i16(0).i16(12).bytes(b"AA"));
    let got: Vec<bool> = (0..8).map(|x| a.pixel(&mut s, p, x, 10) != 0xff).collect();
    assert_eq!(got, [true, false, true, false, true, false, true, false]);
    // a gradient, and a source twice its size
    let g = a.id(5);
    a.ask(&mut s, r, 34, w().u32(g).u32(0).u32(0).u32(40 << 16).u32(0).u32(2).u32(0).u32(1 << 16).zeros(6).u16(0xffff).u16(0xffff).u16(0xffff).u16(0xffff).u16(0xffff));
    a.ask(&mut s, r, 8, w().u8(1).zeros(3).u32(g).u32(0).u32(pic).zeros(12).u16(40).u16(20));
    let (l, m) = (a.pixel(&mut s, p, 1, 5) & 0xff, a.pixel(&mut s, p, 20, 5) & 0xff);
    assert!(l < 12 && (120..140).contains(&m), "{l} {m}");
    assert_eq!(a.events(&mut s), []);
}

#[test]
fn waiting_counters_and_damage() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let sync = a.get(&mut s, 98, 0, w().u16(4).u16(0).bytes(b"SYNC"))[9];
    let n = a.id(1);
    a.ask(&mut s, sync, 2, w().u32(n).u32(0).u32(5));
    // SERVERTIME waited for: what comes after rests until then
    let at = s.now + 100;
    a.ask(&mut s, sync, 7, w().u32(0x53).u32(0).u32(0).u32(at).u32(2).zeros(8));
    a.ask(&mut s, sync, 5, w().u32(n));
    assert!(s.out(a.c).is_empty() && !s.busy());
    s.time(at);
    assert!(s.busy());
    s.run(|_| true);
    assert_eq!(u32_at(&a.read(&mut s)[0], 12), 5);
    let d = a.get(&mut s, 98, 0, w().u16(6).u16(0).bytes(b"DAMAGE"))[9];
    let top = a.window(&mut s, 2, ROOT, (0, 0, 50, 50), 0, 0);
    a.ask(&mut s, 8, 0, w().u32(top));
    a.ask(&mut s, d, 1, w().u32(a.id(3)).u32(top).u8(3).zeros(3));
    assert_eq!(a.events(&mut s), [90]);
    a.ask(&mut s, d, 3, w().u32(a.id(3)).u32(0).u32(0));
    a.ask(&mut s, 61, 0, w().u32(top).i16(5).i16(5).u16(3).u16(3));
    let e = a.read(&mut s);
    assert_eq!((e[0][0], u16_at(&e[0], 16), u16_at(&e[0], 20)), (90, 5, 3));
}

/// Requests of every number with bodies half made of things that are there, half of anything.
#[test]
fn anything_at_all() {
    let rounds: u32 = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(20_000);
    let mut seed = 0x9e37_79b9u32;
    let mut rnd = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n.max(1)
    };
    let mut s = server();
    let mut cl: Vec<Cl> = (0..3).map(|_| Cl::new(&mut s)).collect();
    let mut last = String::new();
    for round in 0..rounds {
        let k = rnd(3) as usize;
        let c = &mut cl[k];
        // the extensions and the core half and half
        let (op, data) = if rnd(2) == 0 { (128 + rnd(16) as u8, rnd(62) as u8) } else { (rnd(128) as u8, rnd(5) as u8) };
        // GrabServer and KillClient would only make the rest wait
        if matches!(op, 36 | 113) || op == sync_op() && matches!(data, 7 | 19) {
            continue;
        }
        let mut b = w();
        for _ in 0..rnd(14) {
            b = match rnd(9) {
                0 => b.u32(ROOT),
                1..=3 => b.u32(c.id(rnd(40))),
                4 => b.i16(rnd(400) as i32 - 100).i16(rnd(400) as i32 - 100),
                5 => b.u32(rnd(70)),
                6 => b.u32(rnd(32) << 16 | rnd(32)),
                7 => b.u32(1 << rnd(32)),
                _ => b.u32(rnd(u32::MAX)),
            };
        }
        last.clear();
        use std::fmt::Write;
        let _ = write!(last, "round {round}: {op} {data} {:?}", b.0);
        // what panics says which request it was
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            c.ask(&mut s, op, data, b);
            match rnd(12) {
                0 => s.say(Said::Over(c.id(rnd(40)), rnd(300) as i32, rnd(300) as i32)),
                1 => s.say(Said::Button(1 + rnd(3) as u8, rnd(2) == 0)),
                2 => s.say(Said::Key(8 + rnd(248) as u8, rnd(2) == 0, false)),
                3 => {
                    let t = s.now + rnd(100);
                    s.time(t);
                    s.repeat();
                }
                _ => {}
            }
            s.after();
        }));
        assert!(done.is_ok(), "{last}");
        let n = s.out(c.c).len();
        s.wrote(c.c, n);
        for (d, _) in s.dead() {
            s.gone(d);
            cl.retain(|c| c.c != d);
            cl.push(Cl::new(&mut s));
        }
        if rnd(4000) == 0 {
            s.gone(cl[0].c);
            cl.remove(0);
            cl.push(Cl::new(&mut s));
        }
    }
    for c in &cl {
        let m = s.client(c.c).map_or(0, |c| c.mem.get());
        assert!(m <= MOST_MEMORY);
        s.gone(c.c);
    }
    // nothing of theirs is left
    assert_eq!((s.res.len(), s.windows.len(), s.tops.len(), s.damages.len(), s.alarms.len(), s.sel_watch.len()), (1, 1, 0, 0, 0, 0));
}

fn sync_op() -> u8 {
    crate::sync::OP
}

#[test]
fn an_empty_pointer() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let (p, k) = (a.id(1), a.id(2));
    a.ask(&mut s, 53, 1, w().u32(p).u32(ROOT).u16(1).u16(1));
    // GTK's: 1 x 1, its hot spot at (1, 1); further out is refused
    a.ask(&mut s, 93, 0, w().u32(k).u32(p).u32(p).zeros(12).u16(1).u16(1));
    assert!(a.read(&mut s).is_empty());
    a.ask(&mut s, 93, 0, w().u32(a.id(3)).u32(p).u32(p).zeros(12).u16(2).u16(1));
    assert_eq!(a.read(&mut s)[0][..2], [0, 8]);
}

#[test]
fn a_grab_by_xinput() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let top = a.window(&mut s, 1, ROOT, (0, 0, 50, 50), 0, 0);
    a.ask(&mut s, 8, 0, w().u32(top));
    a.read(&mut s);
    s.say(Said::Over(top, 5, 5));
    // GTK's: a mask of one word, presses and releases; then a press comes as XInput's own event
    let r = a.get(&mut s, crate::xi2::OP, 51, w().u32(top).u32(0).u32(0).u16(2).bytes(&[1, 1, 0, 0]).u16(1).u32(1 << 4 | 1 << 5));
    assert_eq!((r[0], r[8]), (1, 0));
    s.say(Said::Button(1, true));
    let e = a.read(&mut s);
    assert_eq!((e[0][0], u16_at(&e[0], 8), u32_at(&e[0], 16)), (35, 4, 1));
    a.ask(&mut s, crate::xi2::OP, 52, w().u32(0).u16(2).u16(0));
    assert!(a.read(&mut s).is_empty() && s.input.pointer.is_none());
}

#[test]
fn a_large_picture_read_back() {
    let mut s = server();
    let mut a = Cl::new(&mut s);
    let p = a.id(1);
    // 64 MiB and its header: more than may wait, and still an answer to one question
    a.ask(&mut s, 53, 24, w().u32(p).u32(ROOT).u16(4096).u16(4096));
    a.ask(&mut s, 73, 2, w().u32(p).i16(0).i16(0).u16(4096).u16(4096).u32(u32::MAX));
    // taken a little at a time, it is not moved each time
    let (mut n, began) = (0, std::time::Instant::now());
    while !s.out(a.c).is_empty() {
        let k = s.out(a.c).len().min(20_000);
        s.wrote(a.c, k);
        n += k;
    }
    assert_eq!(n, 32 + (4096 * 4096 * 4));
    assert!(s.dead().is_empty() && began.elapsed().as_millis() < 2000, "{:?}", began.elapsed());
}
