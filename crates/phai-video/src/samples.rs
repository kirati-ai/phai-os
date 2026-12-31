//! A plane of a decoded frame whose memory goes back to the decoder that made it: a 1080p frame is some six
//! megabytes, and new memory for each one costs the system its pages again for every picture (measured on an i3
//! under Phai Kernel: 0.7 us a page with one thread asking, 3 us with four).

use std::sync::{Arc, Mutex, Weak};

/// How many planes a decoder keeps for the next frames: four frames' (a queue that comes back all at once, after a
/// jump, is not all kept).
const KEPT: usize = 12;

/// The planes given back, of one decoder. When the decoder is gone, so are they.
#[derive(Default)]
pub(crate) struct Spare(Mutex<Vec<Vec<u16>>>);

impl Spare {
    /// An empty plane with room for `n` samples.
    pub fn take(&self, n: usize) -> Vec<u16> {
        let old = {
            let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
            s.iter().rposition(|v| v.capacity() >= n && v.capacity() / 2 <= n).map(|i| s.swap_remove(i))
        };
        let mut v = old.unwrap_or_else(|| Vec::with_capacity(n));
        v.clear();
        v
    }

    /// Everything kept is let go (frames of another size come).
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// The samples of one plane, read as a slice.
#[derive(Default)]
pub struct Samples {
    v: Vec<u16>,
    home: Weak<Spare>,
}

impl Samples {
    /// Samples whose memory goes back to `home` when they are dropped.
    pub(crate) fn of(v: Vec<u16>, home: &Arc<Spare>) -> Samples {
        Samples { v, home: Arc::downgrade(home) }
    }
}

impl Drop for Samples {
    fn drop(&mut self) {
        let Some(home) = self.home.upgrade() else { return };
        let mut s = home.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.len() < KEPT && self.v.capacity() > 0 {
            s.push(std::mem::take(&mut self.v));
        }
    }
}

impl From<Vec<u16>> for Samples {
    fn from(v: Vec<u16>) -> Samples {
        Samples { v, home: Weak::new() }
    }
}

impl std::ops::Deref for Samples {
    type Target = [u16];
    fn deref(&self) -> &[u16] {
        &self.v
    }
}

impl<'a> IntoIterator for &'a Samples {
    type Item = &'a u16;
    type IntoIter = std::slice::Iter<'a, u16>;
    fn into_iter(self) -> Self::IntoIter {
        self.v.iter()
    }
}

/// A copy is its holder's own: its memory goes back to no one.
impl Clone for Samples {
    fn clone(&self) -> Samples {
        self.v.clone().into()
    }
}

impl std::fmt::Debug for Samples {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.v.fmt(f)
    }
}

impl PartialEq for Samples {
    fn eq(&self, o: &Samples) -> bool {
        self.v == o.v
    }
}

impl Eq for Samples {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_goes_back_and_is_used_again() {
        let spare = Arc::new(Spare::default());
        let mut v = spare.take(1000);
        v.resize(1000, 7);
        let at = v.as_ptr();
        let s = Samples::of(v, &spare);
        // a copy keeps to itself
        drop(s.clone());
        assert!(spare.0.lock().unwrap().is_empty());
        drop(s);
        // a plane much smaller does not hold a large one's memory; one as large gets it, empty
        let small = spare.take(10);
        assert_ne!(small.as_ptr(), at);
        let v = spare.take(900);
        assert_eq!((v.as_ptr(), v.len()), (at, 0));
        // no more than KEPT, however many come back
        let many: Vec<Samples> = (0..50).map(|_| Samples::of(vec![0; 100], &spare)).collect();
        drop(many);
        assert_eq!(spare.0.lock().unwrap().len(), KEPT);
        spare.clear();
        assert!(spare.0.lock().unwrap().is_empty());
        // the decoder gone before its frames: they are let go as any memory
        let last = Samples::of(vec![1, 2, 3], &spare);
        drop(spare);
        assert_eq!(&last[..], [1, 2, 3]);
    }
}
