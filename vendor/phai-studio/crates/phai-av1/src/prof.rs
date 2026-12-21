//! Where the decoder's time goes, stage by stage, for the speed test. Only test builds count:
//! in every other build `time` gives a timer of no size that does nothing.

/// The stages timed. Each counts the time of all threads together (processor time), so on
/// several threads they add up to more than the time on the clock.
#[derive(Clone, Copy, Debug)]
pub enum Stage {
    /// Whole tiles: symbol decoding and block parsing are this less the stages inside it.
    Tiles,
    /// The coefficients read (5.11.39), inside Tiles.
    Coeffs,
    /// find_mv_stack and the warp samples (7.10.2, 7.10.4), inside Tiles.
    MvPred,
    /// Intra, palette and chroma-from-luma prediction (7.11.2, 7.11.4, 7.11.5), inside Tiles.
    Intra,
    /// Inter prediction (7.11.3), inside Tiles.
    Inter,
    /// The block warp process (7.11.3.5), inside Inter.
    Warp,
    /// Overlapped motion compensation (7.11.3.10), inside Inter.
    Obmc,
    /// Dequantization, the inverse transform and its addition (7.12.3), inside Tiles.
    Recon,
    /// The CDFs copied, the tiles' samples gathered into the frame's, the segment map and the
    /// motion field kept (7.19, 7.20).
    Copies,
    /// The motion field estimation (7.9).
    MotionField,
    LoopFilter,
    Cdef,
    Superres,
    LoopRestoration,
    /// The output picture copied out of the reference (7.18).
    Output,
    FilmGrain,
    /// Counted, not timed: the loop filter's edges looked at, and those filtered.
    LfEdges,
    LfFiltered,
    /// Wall time: the tiles of a frame from the first started to the last done, and the whole
    /// of decode_frame.
    TileWall,
    Frame,
    /// Inside LoopFilter: the samples loaded, filtered and stored (the rest is the edges'
    /// set-up).
    LfFilter,
}

pub const STAGES: [Stage; 21] = [
    Stage::Tiles,
    Stage::Coeffs,
    Stage::MvPred,
    Stage::Intra,
    Stage::Inter,
    Stage::Warp,
    Stage::Obmc,
    Stage::Recon,
    Stage::Copies,
    Stage::MotionField,
    Stage::LoopFilter,
    Stage::Cdef,
    Stage::Superres,
    Stage::LoopRestoration,
    Stage::Output,
    Stage::FilmGrain,
    Stage::LfEdges,
    Stage::LfFiltered,
    Stage::TileWall,
    Stage::Frame,
    Stage::LfFilter,
];

#[cfg(test)]
mod on {
    use super::Stage;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::Instant;

    pub static ON: AtomicBool = AtomicBool::new(false);
    pub static NS: [AtomicU64; 21] = [const { AtomicU64::new(0) }; 21];
    pub static CALLS: [AtomicU64; 21] = [const { AtomicU64::new(0) }; 21];

    pub struct Timer(Option<(usize, Instant)>);

    #[inline]
    pub fn time(s: Stage) -> Timer {
        if ON.load(Ordering::Relaxed) {
            Timer(Some((s as usize, Instant::now())))
        } else {
            Timer(None)
        }
    }

    impl Drop for Timer {
        fn drop(&mut self) {
            if let Some((s, t)) = self.0 {
                NS[s].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                CALLS[s].fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// One more of a counted stage.
    #[inline]
    pub fn count(s: Stage) {
        if ON.load(Ordering::Relaxed) {
            CALLS[s as usize].fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counting on (the counts cleared first) or off (the counts kept for `read`).
    pub fn start(on: bool) {
        if on {
            for n in NS.iter().chain(&CALLS) {
                n.store(0, Ordering::Relaxed);
            }
            if let Ok(mut t) = TOOLS.lock() {
                t.clear();
            }
        }
        ON.store(on, Ordering::Relaxed);
    }

    /// What the frames decoded used (tiles, filters...), each once.
    pub static TOOLS: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

    pub fn tool(s: String) {
        if ON.load(Ordering::Relaxed) {
            if let Ok(mut t) = TOOLS.lock() {
                t.insert(s);
            }
        }
    }

    pub fn tools() -> Vec<String> {
        TOOLS.lock().map(|t| t.iter().cloned().collect()).unwrap_or_default()
    }

    /// Each stage's seconds.
    pub fn read() -> Vec<(Stage, f64)> {
        super::STAGES.iter().map(|&s| (s, NS[s as usize].load(Ordering::Relaxed) as f64 * 1e-9)).collect()
    }

    /// How many times each stage was timed.
    pub fn calls() -> Vec<(Stage, u64)> {
        super::STAGES.iter().map(|&s| (s, CALLS[s as usize].load(Ordering::Relaxed))).collect()
    }
}

#[cfg(test)]
pub use on::{calls, count, read, start, time, tool, tools};

#[cfg(not(test))]
pub struct Timer;

#[cfg(not(test))]
#[inline(always)]
pub fn time(_: Stage) -> Timer {
    Timer
}

#[cfg(not(test))]
#[inline(always)]
pub fn tool(_: String) {}

#[cfg(not(test))]
#[inline(always)]
pub fn count(_: Stage) {}
