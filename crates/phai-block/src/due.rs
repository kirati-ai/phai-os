//! When the next whole write-back is due.

/// Rounds `every` ticks apart, by a clock the caller reads: its own sleeps, however long each of them lasts, change nothing.
pub struct Due {
    every: u64,
    next: u64,
}

impl Due {
    pub fn new(now: u64, every: u64) -> Due {
        Due { every, next: now.saturating_add(every) }
    }

    /// Whether the round is due; asked again after it is done (`done`).
    pub fn is(&self, now: u64) -> bool {
        now >= self.next
    }

    /// The round is over: the next one begins `every` after its end, so a disk slower than that is left time for others.
    pub fn done(&mut self, now: u64) {
        self.next = now.saturating_add(self.every);
    }
}
