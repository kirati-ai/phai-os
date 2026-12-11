//! What plays next: the queue of songs (files, so a song outside the library plays too), the one
//! playing, shuffle and repeat, as Windows' players have them.
//!
//! Shuffle is an order over the queue (Fisher-Yates), the song playing first in it, so turning it
//! off goes on from that song in the queue's own order; each round of repeat-all shuffles again.
//! Every change is one pass over the queue at most.

use std::path::PathBuf;

/// Repeat: off, the whole queue, or one song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    /// The next of off, all, one (the repeat button's turn).
    pub fn turned(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Repeat::Off => "off",
            Repeat::All => "all",
            Repeat::One => "one",
        }
    }

    pub fn from_name(s: &str) -> Repeat {
        match s {
            "all" => Repeat::All,
            "one" => Repeat::One,
            _ => Repeat::Off,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Queue {
    pub items: Vec<PathBuf>,
    /// The play order: places in `items` (0, 1, 2... unless shuffled).
    order: Vec<usize>,
    /// Where in `order` the song playing is; None: none yet.
    pos: Option<usize>,
    pub shuffle: bool,
    pub repeat: Repeat,
    seed: u64,
}

impl Queue {
    pub fn new(seed: u64) -> Queue {
        Queue { seed: seed | 1, ..Queue::default() }
    }

    fn rand(&mut self, below: usize) -> usize {
        // xorshift64*: enough for an order of songs
        self.seed ^= self.seed >> 12;
        self.seed ^= self.seed << 25;
        self.seed ^= self.seed >> 27;
        (self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D) % below.max(1) as u64) as usize
    }

    /// The order made again: in place, or shuffled with `first` (a place in `items`) first.
    fn reorder(&mut self, first: Option<usize>) {
        self.order = (0..self.items.len()).collect();
        if self.shuffle {
            for i in (1..self.order.len()).rev() {
                let j = self.rand(i + 1);
                self.order.swap(i, j);
            }
            if let Some(f) = first {
                if let Some(k) = self.order.iter().position(|&x| x == f) {
                    self.order.swap(0, k);
                }
            }
            self.pos = first.map(|_| 0);
        } else {
            self.pos = first;
        }
    }

    /// The queue made of `items`, `start` (a place in them) playing.
    pub fn set(&mut self, items: Vec<PathBuf>, start: usize) {
        self.items = items;
        let first = (start < self.items.len()).then_some(start);
        self.reorder(first);
    }

    /// The place in `items` of the song playing.
    pub fn current(&self) -> Option<usize> {
        self.pos.and_then(|p| self.order.get(p).copied())
    }

    pub fn current_path(&self) -> Option<&PathBuf> {
        self.current().map(|i| &self.items[i])
    }

    /// The song at place `i` of `items` made the one playing.
    pub fn jump(&mut self, i: usize) -> Option<&PathBuf> {
        let k = self.order.iter().position(|&x| x == i)?;
        self.pos = Some(k);
        self.items.get(i)
    }

    /// Shuffle on or off; the song playing stays playing.
    pub fn set_shuffle(&mut self, on: bool) {
        self.shuffle = on;
        let cur = self.current();
        self.reorder(cur);
    }

    /// The song after this one: when a song ends (`auto`, repeat-one plays it again) or the next
    /// button (it goes on). At the end: the first again with repeat-all (shuffled anew), else none.
    pub fn next(&mut self, auto: bool) -> Option<PathBuf> {
        if self.items.is_empty() {
            return None;
        }
        if auto && self.repeat == Repeat::One && self.pos.is_some() {
            return self.current_path().cloned();
        }
        let next = self.pos.map_or(0, |p| p + 1);
        if next < self.order.len() {
            self.pos = Some(next);
        } else if self.repeat != Repeat::Off || !auto {
            if self.repeat == Repeat::Off {
                // the next button on the last song: stays there (Windows' players stop)
                return None;
            }
            if self.shuffle {
                let last = self.current();
                self.reorder(None);
                // a new round does not begin with the song that just ended
                if self.order.len() > 1 && self.order.first().copied() == last {
                    let n = self.order.len();
                    self.order.swap(0, n - 1);
                }
            }
            self.pos = Some(0);
        } else {
            return None;
        }
        self.current_path().cloned()
    }

    /// The song before this one (the first stays the first, unless repeat-all goes round).
    pub fn prev(&mut self) -> Option<PathBuf> {
        let p = self.pos?;
        if p > 0 {
            self.pos = Some(p - 1);
        } else if self.repeat == Repeat::All && !self.order.is_empty() {
            self.pos = Some(self.order.len() - 1);
        }
        self.current_path().cloned()
    }

    /// Songs put right after the one playing (เล่นถัดไป): next in the order, shuffled or not.
    pub fn play_next(&mut self, paths: Vec<PathBuf>) {
        let at_item = self.current().map_or(0, |c| c + 1);
        let at_order = self.pos.map_or(0, |p| p + 1);
        self.insert(at_item, at_order, paths);
    }

    /// Songs put at the end (เพิ่มในคิว); shuffled, each at a random place still to come.
    pub fn add(&mut self, paths: Vec<PathBuf>) {
        if !self.shuffle {
            let (at_item, at_order) = (self.items.len(), self.order.len());
            self.insert(at_item, at_order, paths);
            return;
        }
        // shuffled: what is still to come and the new songs shuffled together (one pass, however
        // many are added)
        let from = self.items.len();
        self.items.extend(paths);
        let keep = self.pos.map_or(0, |p| p + 1).min(self.order.len());
        let mut rest: Vec<usize> = self.order[keep..].to_vec();
        rest.extend(from..self.items.len());
        for i in (1..rest.len()).rev() {
            let j = self.rand(i + 1);
            rest.swap(i, j);
        }
        self.order.truncate(keep);
        self.order.extend(rest);
    }

    fn insert(&mut self, at_item: usize, at_order: usize, paths: Vec<PathBuf>) {
        let n = paths.len();
        if n == 0 {
            return;
        }
        // the places after it move along
        for o in &mut self.order {
            if *o >= at_item {
                *o += n;
            }
        }
        self.items.splice(at_item..at_item, paths);
        let at_order = at_order.min(self.order.len());
        self.order.splice(at_order..at_order, at_item..at_item + n);
        if let Some(p) = self.pos {
            if at_order <= p {
                self.pos = Some(p + n);
            }
        }
    }

    /// The songs at places `which` of `items` taken out. True when the one playing was among
    /// them (the player goes on to the next).
    pub fn remove(&mut self, which: &[usize]) -> bool {
        let gone: std::collections::HashSet<usize> = which.iter().copied().filter(|&i| i < self.items.len()).collect();
        if gone.is_empty() {
            return false;
        }
        let cur = self.current();
        let was_playing = cur.is_some_and(|c| gone.contains(&c));
        // how many removed before each place: one pass
        let mut shift = vec![0usize; self.items.len() + 1];
        for i in 0..self.items.len() {
            shift[i + 1] = shift[i] + usize::from(gone.contains(&i));
        }
        let old_pos = self.pos;
        let mut new_pos: Option<usize> = None;
        let mut order = Vec::with_capacity(self.order.len());
        for (k, &o) in self.order.iter().enumerate() {
            if gone.contains(&o) {
                continue;
            }
            if old_pos.is_some_and(|p| k <= p) {
                new_pos = Some(order.len());
            }
            order.push(o - shift[o]);
        }
        let mut i = 0;
        self.items.retain(|_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
        self.order = order;
        // the last song kept at or before the one that played: the one playing, or (when it went)
        // the one before it, so the next is the one after it; none kept before: the first is next
        self.pos = new_pos;
        was_playing
    }

    /// Everything taken out.
    pub fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
        self.pos = None;
    }

    /// The song at place `from` moved to place `to` (the queue's own order; up and down).
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return;
        }
        let cur = self.current();
        let p = self.items.remove(from);
        self.items.insert(to, p);
        let map = |i: usize| -> usize {
            if i == from {
                to
            } else if from < to && i > from && i <= to {
                i - 1
            } else if to < from && i >= to && i < from {
                i + 1
            } else {
                i
            }
        };
        if self.shuffle {
            for o in &mut self.order {
                *o = map(*o);
            }
        } else {
            self.order = (0..self.items.len()).collect();
            self.pos = cur.map(map);
        }
    }

    /// The songs in the order they will play, from the one playing.
    #[cfg(test)]
    pub fn upcoming(&self) -> impl Iterator<Item = usize> + '_ {
        self.order.iter().copied().skip(self.pos.unwrap_or(0))
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(n: usize) -> Vec<PathBuf> {
        (0..n).map(|i| PathBuf::from(format!("/{i}"))).collect()
    }

    fn name(p: Option<PathBuf>) -> String {
        p.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    }

    #[test]
    fn in_order_with_repeat() {
        let mut q = Queue::new(7);
        q.set(paths(3), 1);
        assert_eq!(q.current(), Some(1));
        assert_eq!(name(q.next(true)), "/2");
        assert_eq!(q.next(true), None, "the end, repeat off");
        q.repeat = Repeat::All;
        assert_eq!(name(q.next(true)), "/0", "round again");
        q.repeat = Repeat::One;
        assert_eq!(name(q.next(true)), "/0", "the same again when it ends");
        assert_eq!(name(q.next(false)), "/1", "the next button goes on");
        assert_eq!(name(q.prev()), "/0");
        assert_eq!(name(q.prev()), "/0", "the first stays");
        q.repeat = Repeat::All;
        assert_eq!(name(q.prev()), "/2", "repeat-all goes round back");
        assert_eq!(Repeat::Off.turned().turned().turned(), Repeat::Off);
    }

    /// Shuffle: every song once a round, the one playing first, off goes on from it in order.
    #[test]
    fn shuffle_plays_each_once() {
        let mut q = Queue::new(12345);
        q.set(paths(50), 10);
        q.set_shuffle(true);
        assert_eq!(q.current(), Some(10));
        let mut seen = vec![q.current().unwrap()];
        while let Some(p) = q.next(true) {
            seen.push(p.to_string_lossy()[1..].parse().unwrap());
        }
        let mut s = seen.clone();
        s.sort();
        assert_eq!(s, (0..50).collect::<Vec<_>>(), "each once");
        assert_ne!(seen, (0..50).collect::<Vec<_>>(), "not in order");
        q.jump(20);
        q.set_shuffle(false);
        assert_eq!(name(q.next(true)), "/21");
    }

    #[test]
    fn next_add_remove_move() {
        let mut q = Queue::new(1);
        q.set(paths(4), 1);
        q.play_next(vec![PathBuf::from("/a"), PathBuf::from("/b")]);
        q.add(vec![PathBuf::from("/z")]);
        let order: Vec<String> = q.upcoming().map(|i| q.items[i].to_string_lossy().into_owned()).collect();
        assert_eq!(order, ["/1", "/a", "/b", "/2", "/3", "/z"]);
        // the one playing taken out: the next is the one after it
        let cur = q.current().unwrap();
        assert!(q.remove(&[cur]));
        assert_eq!(name(q.next(false)), "/a");
        assert!(!q.remove(&[0]), "not the one playing");
        assert_eq!(q.current_path().map(|p| p.to_string_lossy().into_owned()).as_deref(), Some("/a"));
        q.move_item(q.items.len() - 1, 0);
        assert_eq!(q.items[0], PathBuf::from("/z"));
        assert_eq!(q.current_path().map(|p| p.to_string_lossy().into_owned()).as_deref(), Some("/a"), "the one playing stays");
        q.clear();
        assert!(q.is_empty() && q.next(true).is_none() && q.prev().is_none());
        // the first song playing removed
        q.set(paths(3), 0);
        q.remove(&[0]);
        assert_eq!(name(q.next(true)), "/1");
    }

    /// A queue of 50,000: shuffled, added to and removed from without waiting.
    #[test]
    fn a_long_queue() {
        let mut q = Queue::new(99);
        q.set(paths(50_000), 0);
        let t = std::time::Instant::now();
        q.set_shuffle(true);
        q.add(paths(100));
        q.remove(&(0..1000).collect::<Vec<_>>());
        q.play_next(paths(10));
        assert!(t.elapsed().as_secs_f32() < 5.0);
        assert_eq!(q.len(), 50_000 + 100 - 1000 + 10);
        let mut seen: Vec<usize> = q.upcoming().collect();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), q.len(), "the order still has each place once");
    }
}
