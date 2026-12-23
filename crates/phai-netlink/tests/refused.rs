//! No memory for a large block, refused at each place in turn: the first one asked for, then the second, and so on until a
//! run asks for no more. A block past 2 KiB that cannot be refused ends the test program there. (Smaller ones the kernel
//! answers from its floor.)
mod common;
use common::Model;
use phai_netlink::route::*;
use phai_netlink::*;
use phai_watched::Watched;
use std::alloc::Layout;
use std::cell::Cell;

thread_local! {
    /// Inside the crate, not the test.
    static IN: Cell<bool> = const { Cell::new(false) };
    /// Which large block is refused, how many are in a row, and how many were asked for.
    static AT: Cell<u32> = const { Cell::new(u32::MAX) };
    static RUN: Cell<u32> = const { Cell::new(1) };
    static SEEN: Cell<u32> = const { Cell::new(0) };
}
fn refuse(l: &Layout) -> bool {
    if l.size() > 2048 && IN.try_with(Cell::get).unwrap_or(false) {
        let n = SEEN.get();
        SEEN.set(n + 1);
        if n >= AT.get() && n - AT.get() < RUN.get() {
            return true;
        }
    }
    false
}
#[global_allocator]
static G: Watched = Watched { refuse, freed: |_| {} };

/// Runs `f`, whose blocks are counted and may be refused.
fn inside<R>(f: impl FnOnce() -> R) -> R {
    let was = IN.replace(true);
    let r = f();
    IN.set(was);
    r
}

/// Runs `f` with the first large block refused, then with the second... until a run asks for no more; `run` in a row.
#[allow(dead_code)]
fn each(what: &str, run: u32, step: u32, f: impl Fn()) {
    let (mut at, mut most) = (0, 0);
    loop {
        AT.set(at);
        RUN.set(run);
        SEEN.set(0);
        f();
        AT.set(u32::MAX);
        let seen = SEEN.get();
        most = most.max(seen);
        if seen <= at {
            break;
        }
        at += step;
    }
    println!("{what}: refused from each of the first {at} places, {run} in a row; at most {most} large blocks in a run");
    assert!(at > 0, "the run asks for no large block");
}

/// Everything a reader gets, asked again while there is no memory; how often that was.
fn read(s: &mut Socket, m: &Model, room: usize) -> (Vec<(u16, u32)>, u32, u32) {
    let (mut all, mut none) = (vec![], 0);
    loop {
        match inside(|| s.recv(m, room)) {
            Ok(r) => all.extend(Messages::new(&r.bytes).map(|x| x.unwrap()).map(|x| (x.header.kind, x.header.seq))),
            Err(ENOBUFS) => none += 1,
            Err(_) => return (all, none, 0),
        }
        assert!(none < 10);
    }
}

/// Answers and a dump of 1,000 routes: what is refused is told once, and nothing is lost or said twice.
#[test]
fn answers_and_a_dump_wait_for_memory() {
    let mut m = Model::new();
    m.routes = (0..1000u32).map(|i| Route {
        family: AF_INET, dst: Ip::V4((i << 8 | 10 << 24).to_be_bytes()), dst_len: 24, table: 254, protocol: 3, scope: 0, kind: 1,
        gateway: None, oif: Some(2), priority: i, prefsrc: None,
    }).collect();
    let want = {
        let mut s = Socket::new(1);
        s.send(&mut m, &client::dump(5, RTM_GETROUTE, 0), false);
        read(&mut s, &m, 16_384)
    };
    assert_eq!((want.0.iter().filter(|x| x.0 == RTM_NEWROUTE).count(), want.1), (1000, 0));
    let m = std::cell::RefCell::new(m);
    each("a dump of 1,000 routes", 1, 1, || {
        let mut s = Socket::new(1);
        inside(|| s.send(&mut *m.borrow_mut(), &client::dump(5, RTM_GETROUTE, 0), false));
        let got = read(&mut s, &m.borrow(), 16_384);
        assert_eq!(got.0, want.0);
    });
    each("250 answers", 1, 1, || {
        let mut s = Socket::new(1);
        for i in 0..250 {
            inside(|| s.send(&mut *m.borrow_mut(), &client::link_up(i, 77), true));
        }
        let (got, none, _) = read(&mut s, &m.borrow(), 16_384);
        // An answer with no room in the queue is lost, and the reader told so.
        assert!(got.len() == 250 || none > 0, "{} answers, {none}", got.len());
        assert!(got.len() >= 249 && got.windows(2).all(|w| w[0].1 < w[1].1));
    });
}
