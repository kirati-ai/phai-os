//! Where decoding time goes, stage by stage, in test builds only (the speed test turns it on;
//! in other builds `stage!` is nothing).

#[cfg(test)]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The stages timed.
pub const NAMES: [&str; 11] = ["slice set-up", "mb syntax", "residual parse", "intra", "inter prediction", "inter residual", "deblocking", "picture start", "motion kept", "output", "deblocking rows"];

#[cfg(test)]
pub static ON: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
pub static NS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];

/// Adds the time from its making to its end to a stage.
#[cfg(test)]
pub struct Stage(usize, Option<std::time::Instant>);

#[cfg(test)]
impl Stage {
    #[inline(always)]
    pub fn new(i: usize) -> Stage {
        Stage(i, ON.load(Ordering::Relaxed).then(std::time::Instant::now))
    }
}

#[cfg(test)]
impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(t) = self.1 {
            NS[self.0].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    }
}

/// Times the rest of the block as stage `i` (test builds only).
macro_rules! stage {
    ($i:expr) => {
        #[cfg(test)]
        let _stage = $crate::h264::prof::Stage::new($i);
    };
}
pub(crate) use stage;

/// Clears the times and turns timing on.
#[cfg(test)]
pub fn start() {
    for n in &NS {
        n.store(0, Ordering::Relaxed);
    }
    ON.store(true, Ordering::Relaxed);
}

/// The times so far in milliseconds, and timing turned off.
#[cfg(test)]
pub fn stop() -> Vec<(&'static str, f64)> {
    ON.store(false, Ordering::Relaxed);
    NAMES.iter().zip(&NS).map(|(n, t)| (*n, t.load(Ordering::Relaxed) as f64 / 1e6)).collect()
}
