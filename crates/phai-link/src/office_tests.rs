//! The office over real TCP on 127.0.0.1: joining, meeting again, and every refusal.

use super::*;
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

fn rng(b: &mut [u8]) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static S: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);
    for x in b {
        // splitmix64, one byte at a time: different bytes for every caller and thread
        let mut z = S.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        *x = (z ^ (z >> 31)) as u8;
    }
}

fn office() -> Arc<Office> {
    Arc::new(Office::new("PHAI-SERVER", Keys::generate(rng), Machines::default()))
}

/// A server thread answering one connection; the client's end of it.
fn connect(office: &Arc<Office>, now: u64) -> (TcpStream, JoinHandle<Result<Peer<TcpStream>, Error>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let o = office.clone();
    let h = thread::spawn(move || {
        let (s, from) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        o.serve(s, from.ip(), now, rng)
    });
    let c = TcpStream::connect(addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    (c, h)
}

#[test]
fn join_with_the_pin_then_meet_again() {
    let o = office();
    let pin = o.pins.lock().unwrap().make(1000, rng);
    let desk = Keys::generate(rng);

    let (c, h) = connect(&o, 1000);
    let (mut link, kept) = join(c, &pin, &desk, "desk-1", rng).unwrap();
    let mut peer = h.join().unwrap().unwrap();
    assert!(peer.joined);
    assert_eq!(peer.machine, Machine { key: desk.public, name: "desk-1".into(), joined: 1000 });
    assert_eq!(kept, Kept { server_key: o.keys.public, server_name: "PHAI-SERVER".into(), my_name: "desk-1".into(), address: None });
    assert_eq!(link.hash(), peer.link.hash(), "both ends see the same handshake");
    link.send("สวัสดี".as_bytes()).unwrap();
    assert_eq!(peer.link.recv().unwrap(), "สวัสดี".as_bytes());
    peer.link.send(b"ok").unwrap();
    assert_eq!(link.recv().unwrap(), b"ok");
    assert!(o.pins.lock().unwrap().shown(1001).is_none(), "the PIN is used up");

    // what the Desktop saved brings it back, with no PIN
    let kept = Kept::parse(&kept.to_text()).unwrap();
    let (c, h) = connect(&o, 2000);
    let (mut link, name) = again(c, &desk, &kept, rng).unwrap();
    let mut peer = h.join().unwrap().unwrap();
    // the Server's name as it says it now (a Desktop keeps it: set-hostname renames a Server), not
    // this machine's own, which the welcome carries
    assert_eq!((name.as_str(), peer.joined, peer.machine.name.as_str()), ("PHAI-SERVER", false, "desk-1"));
    link.send(b"again").unwrap();
    assert_eq!(peer.link.recv().unwrap(), b"again");
}

#[test]
fn three_wrong_pins_void_it() {
    let o = office();
    let pin = o.pins.lock().unwrap().make(0, rng);
    let wrong = format!("{:06}", (pin.parse::<u32>().unwrap() + 1) % 1_000_000);
    for i in 0..3 {
        let (c, h) = connect(&o, 10 + i);
        assert_eq!(join(c, &wrong, &Keys::generate(rng), "desk", rng).err(), Some(Error::Refused(Refusal::WrongPin)));
        assert_eq!(h.join().unwrap().err(), Some(Error::Refused(Refusal::WrongPin)));
    }
    // void now, even with the right one
    let (c, h) = connect(&o, 20);
    assert_eq!(join(c, &pin, &Keys::generate(rng), "desk", rng).err(), Some(Error::Refused(Refusal::NoPin)));
    h.join().unwrap().err().unwrap();
    assert!(o.machines.lock().unwrap().is_empty());
}

#[test]
fn a_pin_out_of_time_and_no_pin() {
    let o = office();
    let (c, h) = connect(&o, 0);
    assert_eq!(join(c, "123456", &Keys::generate(rng), "desk", rng).err(), Some(Error::Refused(Refusal::NoPin)));
    h.join().unwrap().err().unwrap();
    let pin = o.pins.lock().unwrap().make(0, rng);
    let (c, h) = connect(&o, PIN_SECONDS);
    assert_eq!(join(c, &pin, &Keys::generate(rng), "desk", rng).err(), Some(Error::Refused(Refusal::NoPin)));
    h.join().unwrap().err().unwrap();
}

#[test]
fn a_stranger_is_refused_and_a_changed_server_is_seen() {
    let o = office();
    let kept = Kept { server_key: o.keys.public, server_name: "PHAI-SERVER".into(), my_name: "desk".into(), address: None };
    let (c, h) = connect(&o, 0);
    assert_eq!(again(c, &Keys::generate(rng), &kept, rng).err(), Some(Error::Refused(Refusal::Stranger)));
    assert_eq!(h.join().unwrap().err(), Some(Error::Refused(Refusal::Stranger)));

    // a machine the Server keeps, but another server answers at the address
    let desk = Keys::generate(rng);
    o.machines.lock().unwrap().add(desk.public, "desk", 0);
    let other = Kept { server_key: Keys::generate(rng).public, ..kept };
    let (c, h) = connect(&o, 0);
    assert_eq!(again(c, &desk, &other, rng).err(), Some(Error::ServerChanged));
    assert!(matches!(h.join().unwrap().err(), Some(Error::Io(_))), "the Desktop stopped before showing its key");
}

#[test]
fn bad_first_frames_are_refused() {
    let o = office();
    for first in [&[][..], &[1, 2, 3], &[2, 2], &[9]] {
        let (mut c, h) = connect(&o, 0);
        read_frame(&mut c).unwrap();
        write_frame(&mut c, first).unwrap();
        assert_eq!(h.join().unwrap().err(), Some(Error::Bad), "{first:?}");
    }
    // a hello from another version
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let t = thread::spawn(move || write_frame(&mut l.accept().unwrap().0, b"phai-link 2\0X").unwrap());
    let c = TcpStream::connect(addr).unwrap();
    assert_eq!(join(c, "000000", &Keys::generate(rng), "desk", rng).err(), Some(Error::Bad));
    t.join().unwrap();
    // and a name that is no host name is not even sent
    let (c, _h) = connect(&o, 0);
    assert_eq!(join(c, "000000", &Keys::generate(rng), "โต๊ะ 1", rng).err(), Some(Error::Refused(Refusal::BadName)));
}

#[test]
fn the_pin_itself() {
    let mut p = Pins::default();
    let a = p.make(100, rng);
    assert_eq!(a.len(), 6);
    assert!(a.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(p.shown(160), Some(PinShown { digits: a.clone(), seconds_left: PIN_SECONDS - 60, wrong: 0 }));
    let (s1, _) = p.take(160).unwrap();
    let b = p.make(170, rng); // a new PIN voids the old
    p.wrong(s1); // a late wrong try of the old PIN counts against nothing
    assert_eq!(p.shown(170).unwrap().wrong, 0);
    assert!(!p.used(s1, 171), "the old PIN cannot be used");
    let (s2, d) = p.take(171).unwrap();
    assert_eq!(d, b);
    assert!(p.used(s2, 172));
    assert!(!p.used(s2, 172), "nor used twice");
    // a million alike: no digit string is favoured by a skewed draw (a rough look over many)
    let mut first = [0u32; 10];
    for _ in 0..5000 {
        first[(p.make(0, rng).as_bytes()[0] - b'0') as usize] += 1;
    }
    assert!(first.iter().all(|&n| (380..620).contains(&n)), "{first:?}");
}

#[test]
fn tries_per_address() {
    let mut t = Tries::default();
    let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
    for _ in 0..TRIES_PER_MINUTE {
        assert!(t.allow(ip, 0));
    }
    assert!(!t.allow(ip, 59));
    assert!(t.allow(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 21)), 59), "another address is not held up");
    assert!(t.allow(ip, 60), "a minute later");
    // IPv6: the same /64 is one address
    let a = Ipv6Addr::new(0xfd00, 1, 2, 3, 0, 0, 0, 1);
    for i in 0..TRIES_PER_MINUTE as u16 {
        assert!(t.allow(IpAddr::V6(Ipv6Addr::new(0xfd00, 1, 2, 3, i, 9, 9, i)), 0));
    }
    assert!(!t.allow(IpAddr::V6(a), 0));
    // a full table: old ones are cleared, fresh ones fill it and newcomers wait
    let mut t = Tries::default();
    for i in 0..TRIES_TABLE as u32 {
        assert!(t.allow(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + i)), 0));
    }
    assert!(!t.allow(IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)), 30), "busy");
    assert!(t.allow(IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)), 60), "the old minute cleared");
    assert!(t.seen.len() <= TRIES_TABLE);
}

#[test]
fn the_machines_file() {
    let mut m = Machines::default();
    assert_eq!(m.add([1; 32], "desk", 5), "desk");
    assert_eq!(m.add([2; 32], "desk", 6), "desk-2");
    assert_eq!(m.add([3; 32], "desk", 7), "desk-3");
    assert_eq!(m.add([2; 32], "desk", 8), "desk-2", "the same key joining again keeps a free name");
    let long = "a".repeat(63);
    m.add([4; 32], &long, 9);
    let given = m.add([5; 32], &long, 9);
    assert!(given.len() <= 63 && given.ends_with("-2") && good_name(&given));

    let text = m.to_text() + "not a line\n" + &format!("{} 1 bad name\n", hex(&[6; 32]));
    let (back, skipped) = Machines::parse(&text);
    assert_eq!(skipped, 2);
    assert_eq!(back.len(), 5);
    assert_eq!(back.find(&[3; 32]).unwrap().name, "desk-3");
    let mut back = back;
    assert!(back.remove("desk-3"));
    assert!(back.find(&[3; 32]).is_none());
    assert!(!back.remove("desk-3"));
}

#[test]
fn names_and_frames() {
    for n in ["desk", "desk-1", "A9", &"a".repeat(63)] {
        assert!(good_name(n), "{n}");
    }
    for n in ["", "-desk", "desk-", "a b", "โต๊ะ", "a.b", &"a".repeat(64)] {
        assert!(!good_name(n), "{n}");
    }
    let mut out = Vec::new();
    write_frame(&mut out, b"abc").unwrap();
    assert_eq!(out, [0, 3, b'a', b'b', b'c']);
    assert_eq!(read_frame(&mut &out[..]).unwrap(), b"abc");
    assert_eq!(read_frame(&mut &out[..4]).err(), Some(Error::Io(io::ErrorKind::UnexpectedEof)));
    assert!(write_frame(&mut Vec::new(), &vec![0; 65536]).is_err());
    assert!(Kept::parse("# nothing\n").is_none());
    assert!(Kept::parse(&format!("{} S desk 10.0.0.2 extra", hex(&[1; 32]))).is_none());
    // a file from before the address was kept, and one with it
    let old = Kept::parse(&format!("{} S desk", hex(&[1; 32]))).unwrap();
    assert_eq!(old.address, None);
    let with = Kept { address: Some("10.0.0.2:7419".into()), ..old.clone() };
    assert_eq!(Kept::parse(&with.to_text()), Some(with));
    // an address with a space is not written (it would break the line)
    assert_eq!(Kept::parse(&Kept { address: Some("a b".into()), ..old.clone() }.to_text()), Some(old));
}
