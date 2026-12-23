use phai_block::Due;

/// What was written just after a round waits `every` and one sleep at most, though each sleep lasts longer than it was asked
/// for. Counted by the sleeps asked for, 500 ticks took 1,000 with sleeps of 10 that lasted 20.
#[test]
fn a_round_comes_by_the_clock_not_by_the_sleeps() {
    for lasts in [10, 11, 20, 37, 700] {
        let (mut now, mut due) = (1_000_000, Due::new(1_000_000, 500));
        for _ in 0..50 {
            let from = now;
            while !due.is(now) {
                now += lasts;
            }
            assert!((500..500 + lasts).contains(&(now - from)), "sleeps of {lasts}: {}", now - from);
            // A round that takes long is not followed by the next at once.
            now += 900;
            due.done(now);
            assert!(!due.is(now) && !due.is(now + 499) && due.is(now + 500));
        }
    }
    assert!(!Due::new(u64::MAX - 1, 500).is(u64::MAX - 1));
}
