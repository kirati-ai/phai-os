//! No memory for a large block, refused at each place in turn: the first one asked for, then the second, and so on until a
//! run asks for no more. A block past 2 KiB that cannot be refused ends the test program there. (Smaller ones the kernel
//! answers from its floor.) And a machine that says no when a set asks for its many small ones.
mod common;
use common::random::*;
use common::*;
use phai_filter::door::{self, DoorError};
use phai_filter::rules::tcp as f;
use phai_filter::*;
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

#[test]
fn a_large_block_refused_at_each_place() {
    let mut r = Rng(0x51);
    let set = random_set(&mut r, 1500);
    let bytes = door::encode(&set);
    let packets: Vec<_> = (0..20).map(|_| random_packet(&mut r)).collect();
    let (mut said, mut taken) = (Cell::new(0), Cell::new(0));
    each("a set of 1,500 rules", 1, 1, || {
        let mut fl = Filter::new(Config::default());
        match inside(|| fl.load(Caps::ADMIN, &bytes)) {
            Ok(_) => {
                taken.set(taken.get() + 1);
                assert_eq!(fl.set(), &set);
            }
            Err(e) => {
                assert_eq!(e, DoorError::NoMemory);
                assert_eq!(fl.set(), &RuleSet::closed(), "the set in use stays");
                said.set(said.get() + 1);
            }
        }
        for (p, state) in &packets {
            assert_eq!(inside(|| fl.decide(p, *state)), fl.decide_by_walking(p, *state));
        }
        if let Some(c) = inside(|| fl.try_counters()) {
            inside(|| c.try_encode());
        }
    });
    println!("refused {} times, taken {}", said.get_mut(), taken.get_mut());
    assert!(*said.get_mut() > 0 && *taken.get_mut() > 0);
}

#[test]
fn a_connection_there_is_no_memory_for_is_dropped() {
    let far = |i: usize| Ip::V4([8, (i >> 16) as u8, (i >> 8) as u8, i as u8]);
    let syn = |i: usize| tcp(Ip::V4([10, 0, 0, 1]), far(i), 50000, 443, 1, 0, f::SYN, &[]);
    each("3,000 connections", 1, 1, || {
        let mut fl = Filter::new(Config::default());
        let mut dropped = 0;
        for i in 0..3000 {
            let b = syn(i);
            if inside(|| fl.check(0, Dir::Out, b"eth0", &b)) == Action::Drop {
                dropped += 1;
                assert_eq!(inside(|| fl.check(0, Dir::Out, b"eth0", &b)), Action::Accept, "asked again, it is let through");
            }
        }
        assert!(dropped <= 1);
        assert_eq!(fl.table().len(), 3000);
        inside(|| fl.poll(1 << 40, 5000));
        fl.table().check().unwrap();
    });
}

#[test]
fn a_set_asks_before_it_takes() {
    let mut r = Rng(0x52);
    let bytes = door::encode(&random_set(&mut r, rules::MAX_RULES));
    let mut asked = 0usize;
    let held = Cell::new(0);
    assert!(Prepared::read_within(&bytes, &mut |n| { asked += n; held.set(held.get() + 1); true }).is_ok());
    println!("{} rules asked for {} KiB in {} questions", rules::MAX_RULES, asked >> 10, held.get());
    // A machine with 1 MiB to spare: refused, not stopped.
    let mut left = 1usize << 20;
    let r = Prepared::read_within(&bytes, &mut |n| left.checked_sub(n).map(|l| left = l).is_some());
    assert!(matches!(r, Err(DoorError::NoMemory)));
}
