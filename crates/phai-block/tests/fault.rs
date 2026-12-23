//! A failed write-back is told to everyone it concerns, once each.
use phai_block::Faults;

#[test]
fn each_opener_is_told_once() {
    let f = Faults::new();
    let (mut a, mut b) = (f.mark(), f.mark());
    assert!(!f.told(&mut a) && !f.told(&mut b));
    f.failed();
    f.failed();
    assert!(f.told(&mut a) && !f.told(&mut a), "once");
    assert!(f.told(&mut b) && !f.told(&mut b), "a's sync does not eat b's");
    let mut c = f.mark();
    assert!(!f.told(&mut c), "it was told before c opened");
    f.failed();
    assert!(f.told(&mut c) && f.told(&mut a) && f.told(&mut b));
}

#[test]
fn a_failure_nobody_heard_of_waits_for_the_next_to_open() {
    let f = Faults::new();
    f.failed();
    let (mut a, mut b) = (f.mark(), f.mark());
    assert!(f.told(&mut a) && f.told(&mut b));
    assert!(!f.told(&mut f.mark()));
}

/// Against a plain list of failures, in any order of opening, failing and syncing.
#[test]
fn as_a_plain_list_says() {
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut r = |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    for _ in 0..2_000 {
        let f = Faults::new();
        let (mut failed, mut heard) = (0u64, true);
        let mut open: Vec<(phai_block::Mark, u64)> = vec![];
        for _ in 0..40 {
            match r(4) {
                0 => {
                    f.failed();
                    (failed, heard) = (failed + 1, false);
                }
                1 => open.push((f.mark(), if heard { failed } else { failed - 1 })),
                _ if !open.is_empty() => {
                    let i = r(open.len() as u64) as usize;
                    let (m, knows) = &mut open[i];
                    assert_eq!(f.told(m), *knows < failed);
                    if *knows < failed {
                        heard = true;
                    }
                    *knows = failed;
                }
                _ => (),
            }
        }
    }
}

#[test]
fn none_is_lost_between_threads() {
    let f = Faults::new();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let mut m = f.mark();
                for _ in 0..20_000 {
                    f.failed();
                    assert!(f.told(&mut m), "my own failure, at least");
                }
            });
        }
    });
}
