//! The plan against the reference: random sets and 1,000,000 random packets (PHAI_FUZZ_ROUNDS changes the
//! count); the compiled matcher must pick the same rule as walking every rule, for every packet and every
//! connection state.

mod common;
use common::*;
use common::random::*;
use phai_filter::door;
use phai_filter::*;

#[test]
fn the_plan_and_the_walk_agree_on_a_million_packets() {
    let total = rounds(1_000_000);
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let mut done = 0;
    let mut decided_by_rule = 0usize;
    let mut sets = 0;
    while done < total {
        let n = match r.below(10) {
            0 => 0,
            1 => 2_000,
            _ => r.below(200) as usize,
        };
        let set = random_set(&mut r, n);
        set.check().expect("the generator makes valid rules");
        let mut f = Filter::new(Config::default());
        f.load(Caps::ADMIN, &door::encode(&set)).expect("a valid set is taken");
        assert_eq!(f.set(), &set, "the door gives back the set written");
        sets += 1;
        for _ in 0..(10_000).min(total - done) {
            let (p, state) = random_packet(&mut r);
            let fast = f.decide(&p, state);
            let slow = f.decide_by_walking(&p, state);
            assert_eq!(fast, slow, "set {sets} ({n} rules), packet {p:?} state {state}");
            if fast.1.is_some() {
                decided_by_rule += 1;
            }
            done += 1;
        }
    }
    // the pools are small so that rules decide often; a quarter or more is decided by a rule
    assert!(decided_by_rule * 4 >= done, "only {decided_by_rule} of {done} decided by a rule");
    println!("{done} packets over {sets} sets, {decided_by_rule} decided by a rule");
}

#[test]
fn the_plan_stays_small_for_the_largest_set() {
    let mut r = Rng(7);
    let set = random_set(&mut r, rules::MAX_RULES);
    let plan = Plan::compile(&set);
    // every rule at most 32 entries (a range's cover in the tree; EXPAND_RANGE ports) in each of two families
    assert!(plan.size() <= rules::MAX_RULES * 32 * 2, "{}", plan.size());
}
