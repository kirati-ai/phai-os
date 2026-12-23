//! The table against a model, keys that outlive their values, and memory refused at every place it is asked for.

use phai_slots::*;
use std::alloc::Layout;
use std::cell::Cell;
use std::collections::BTreeMap;

#[path = "../../phai-watched/src/scarce.rs"]
mod scarce;

thread_local! {
    static LEFT: Cell<usize> = const { Cell::new(usize::MAX) };
    static LARGEST: Cell<usize> = const { Cell::new(0) };
    static LIVE: Cell<i64> = const { Cell::new(0) };
}
#[global_allocator]
static G: scarce::Scarce = scarce::Scarce(ask);
/// Notes the largest piece asked for and what is held, and refuses after so many.
fn ask(l: Layout, wanted: bool) -> bool {
    let size = l.size() as i64;
    if !wanted {
        let _ = LIVE.try_with(|c| c.set(c.get() - size));
        return true;
    }
    let left = LEFT.try_with(|c| c.replace(c.get().saturating_sub(usize::from(c.get() != usize::MAX)))).unwrap_or(usize::MAX);
    if left > 0 {
        let _ = LARGEST.try_with(|c| c.set(c.get().max(l.size())));
        let _ = LIVE.try_with(|c| c.set(c.get() + size));
    }
    left > 0
}

#[test]
fn as_a_map_does() {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let mut s = Slots::new();
    let mut m: BTreeMap<Key, String> = BTreeMap::new();
    let mut gone: Vec<Key> = vec![];
    for i in 0..60_000 {
        // It grows for a while, shrinks for a while.
        if next(10) < if i / 10_000 % 2 == 0 { 7 } else { 3 } {
            let v = format!("{i}");
            let k = s.insert(v.clone()).unwrap();
            assert!(m.insert(k, v).is_none(), "a key given twice");
        } else if !m.is_empty() {
            let k = *m.keys().nth(next(m.len().min(50))).unwrap();
            assert_eq!(s.remove(k), m.remove(&k));
            assert_eq!(s.remove(k), None);
            gone.push(k);
        }
        assert_eq!(s.len(), m.len());
        if let Some(k) = gone.get(next(gone.len().max(1))) {
            assert!(!s.contains(*k) && s.get_mut(*k).is_none());
        }
    }
    assert!(s.iter().map(|(k, v)| (k, v.clone())).eq(m.iter().map(|(k, v)| (*k, v.clone()))));
}

#[test]
fn no_piece_grows_with_the_count() {
    let mut s = Slots::new();
    let base = LIVE.get();
    LARGEST.set(0);
    let n = 1_000_000u32;
    let keys: Vec<Key> = {
        let keys: Vec<Key> = Vec::with_capacity(n as usize);
        LARGEST.set(0);
        (0..n).fold(keys, |mut k, i| {
            k.push(s.insert([i; 4]).unwrap());
            k
        })
    };
    assert!(LARGEST.get() <= 4096, "{} bytes in one piece", LARGEST.get());
    for k in &keys {
        assert_eq!(s.remove(*k).unwrap()[0], k.index);
    }
    let kept = LIVE.get() - base - (n as i64 * size_of::<Key>() as i64);
    assert!(kept <= n as i64 * SLOT_BYTES as i64 * 102 / 100, "{kept} bytes stay");
    // The same slots again, none more.
    for _ in 0..n {
        assert_eq!(s.insert([0; 4]).unwrap().generation, 1);
    }
}

#[test]
fn memory_refused_at_every_place_changes_nothing() {
    // Around the start, a second piece and a second list.
    for start in [0, 1, 255, 256, 257, PER_LIST - 1, PER_LIST, PER_LIST + 1] {
        let mut s = Slots::new();
        for i in 0..start {
            s.insert(i).unwrap();
        }
        for allowed in 0.. {
            LEFT.set(allowed);
            let r = s.insert(start);
            LEFT.set(usize::MAX);
            match r {
                None => {
                    assert_eq!((s.len(), s.iter().count()), (start, start));
                    assert!(allowed < 5);
                }
                Some(k) => {
                    assert_eq!((k.index as usize, k.generation, s.len()), (start, 0, start + 1));
                    assert_eq!(s.remove(k), Some(start));
                    break;
                }
            }
        }
        // Taking out asks for nothing.
        LEFT.set(0);
        let ends: usize = (0..start as u32).filter_map(|index| s.remove(Key { index, generation: 0 })).count();
        LEFT.set(usize::MAX);
        assert_eq!((ends, s.len()), (start, 0));
    }
}

#[test]
fn sort_in_place_is_the_same_as_the_librarys() {
    let mut x = 1u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for n in (0..70).chain([255, 256, 257, 4096, 5000]) {
        // Many equal, few equal, in order, backwards, all the same.
        for kind in 0..5 {
            let mut v: Vec<u64> = (0..n).map(|i| match kind { 0 => next() % 7, 1 => next(), 2 => i, 3 => n - i, _ => 5 }).collect();
            let mut want = v.clone();
            want.sort();
            phai_slots::sort_in_place(&mut v, |a, b| a < b);
            assert_eq!(v, want, "{n} values, kind {kind}");
        }
    }
}

#[test]
fn sort_in_place_looks_no_more_than_2_n_log_n() {
    let n = 1usize << 14;
    for kind in 0..3 {
        let mut v: Vec<usize> = (0..n).map(|i| match kind { 0 => i, 1 => n - i, _ => i ^ 0x1555 }).collect();
        let looks = core::cell::Cell::new(0usize);
        phai_slots::sort_in_place(&mut v, |a, b| {
            looks.set(looks.get() + 1);
            a < b
        });
        assert!(looks.get() <= 2 * n * 15, "{} looks", looks.get());
    }
}
