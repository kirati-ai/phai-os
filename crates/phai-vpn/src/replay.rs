//! Anti-replay sliding window from RFC 6479 (2,048-packet window over 64-bit counters).
//!
//! [`ReplayWindow::would_accept`] is pure and MUST be checked before AEAD decryption;
//! [`ReplayWindow::mark`] mutates the window and MUST be called only after AEAD authentication
//! succeeds, so unauthenticated packets can never advance the window and drop real traffic.

use crate::REJECT_AFTER_MESSAGES;

/// 33 blocks of 64 bits = 2,112 bits: guarantees at least 2,048 packets behind the highest seen
/// counter regardless of bit alignment within the top block (RFC 6479 section 3).
const BLOCKS: usize = 33;
const WINDOW_SPAN: u64 = ((BLOCKS - 1) as u64) * 64; // 2,048

#[derive(Debug, Clone)]
pub struct ReplayWindow {
    top: u64,
    seen_any: bool,
    ring: [u64; BLOCKS],
}

impl Default for ReplayWindow {
    fn default() -> Self {
        ReplayWindow::new()
    }
}

impl ReplayWindow {
    pub fn new() -> ReplayWindow {
        ReplayWindow { top: 0, seen_any: false, ring: [0u64; BLOCKS] }
    }

    /// True if `counter` is below `REJECT_AFTER_MESSAGES`, within the 2,048-packet sliding window
    /// (or newer than `top`), and has not yet been marked. Does not modify state.
    pub fn would_accept(&self, counter: u64) -> bool {
        if counter >= REJECT_AFTER_MESSAGES {
            return false;
        }
        if !self.seen_any || counter > self.top {
            return true;
        }
        let diff = self.top - counter;
        if diff >= WINDOW_SPAN {
            return false;
        }
        let block_idx = ((counter >> 6) as usize) % BLOCKS;
        let bit = 1u64 << (counter & 63);
        (self.ring[block_idx] & bit) == 0
    }

    /// Checks and records `counter` after AEAD authentication has succeeded. Returns `false` if
    /// `counter` was already seen or fell behind the window.
    pub fn mark(&mut self, counter: u64) -> bool {
        if !self.would_accept(counter) {
            return false;
        }
        let new_block = counter >> 6;
        if !self.seen_any {
            self.ring.fill(0);
            self.seen_any = true;
            self.top = counter;
        } else if counter > self.top {
            let old_block = self.top >> 6;
            let step = new_block.saturating_sub(old_block);
            if step >= BLOCKS as u64 {
                self.ring.fill(0);
            } else {
                for b in (old_block + 1)..=new_block {
                    self.ring[(b as usize) % BLOCKS] = 0;
                }
            }
            self.top = counter;
        }
        let idx = (new_block as usize) % BLOCKS;
        self.ring[idx] |= 1u64 << (counter & 63);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequential_duplicates_and_out_of_order() {
        let mut w = ReplayWindow::new();
        assert!(w.mark(0));
        assert!(!w.would_accept(0));
        assert!(!w.mark(0));

        // Jump ahead to 2048: counter 1 is still inside [1..=2048], counter 0 is 2048 behind -> dropped.
        assert!(w.mark(2048));
        assert!(!w.would_accept(0));
        assert!(!w.mark(0));
        assert!(w.would_accept(1));
        assert!(w.mark(1));
        assert!(!w.mark(1));

        // Out-of-order fill across block boundaries
        for &c in &[1999, 64, 63, 65, 1024, 2047, 128] {
            assert!(w.mark(c), "first time {c}");
            assert!(!w.mark(c), "replay {c}");
        }
    }

    #[test]
    fn huge_jump_clears_old_bits_and_rejects_limit() {
        let mut w = ReplayWindow::new();
        for c in 0..100 {
            assert!(w.mark(c));
        }
        assert!(w.mark(100_000));
        assert!(!w.would_accept(97_952)); // 100_000 - 97_952 == 2048 -> outside
        assert!(w.would_accept(97_953));  // 100_000 - 97_953 == 2047 -> inside
        assert!(w.mark(97_953));
        assert!(!w.mark(97_953));

        // WireGuard hard counter ceiling
        assert!(!w.would_accept(REJECT_AFTER_MESSAGES));
        assert!(!w.mark(REJECT_AFTER_MESSAGES));
        assert!(!w.would_accept(u64::MAX));
    }
}
