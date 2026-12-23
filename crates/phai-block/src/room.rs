//! Which cache gives memory back when it is short.
//!
//! The one that holds most first, then the others in turn: a cache that has nothing to give (every block dirty, and its disk
//! not taking them) never keeps the others' from being given. Clean blocks of every cache go before any cache is made to
//! write, since a write waits for its disk and that disk may be the one that stopped answering. Nothing is allocated here.

/// Asks the caches `all` walks to give some back, until one does; how many it gave. `give(c, false)` gives a cache's clean
/// blocks alone, `give(c, true)` writes its dirty ones first. A cache that holds nothing is not asked, any other three times
/// at most.
pub fn make_room<C, I: Iterator<Item = C>>(all: impl Fn() -> I, held: impl Fn(&C) -> usize, mut give: impl FnMut(&C, bool) -> usize) -> usize {
    if let Some(c) = all().max_by_key(|c| held(c)).filter(|c| held(c) > 0) {
        let n = give(&c, false);
        if n > 0 {
            return n;
        }
    }
    for write in [false, true] {
        for c in all().filter(|c| held(c) > 0) {
            let n = give(&c, write);
            if n > 0 {
                return n;
            }
        }
    }
    0
}
