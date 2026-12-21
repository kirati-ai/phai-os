//! Rows shared among the machine's cores: `out` cut into bands of whole rows, each band given to
//! a thread of its own, `f(first_row, band)` filling it. Only `std` (scoped threads); where the
//! machine says nothing of its cores, or a thread cannot be started (wasm, a sandbox), the bands
//! left are filled here, one after another, so the result is the same in every case.

/// At most this many threads, and a band of at least this many values: a small picture is not
/// worth a thread's start.
const MOST_THREADS: usize = 16;
const LEAST_BAND: usize = 1 << 16;

/// A band waiting for its thread: its first row and its values, taken once.
type Slot<'a, T> = std::sync::Mutex<Option<(usize, &'a mut [T])>>;

pub(crate) fn rows<T: Send, F: Fn(usize, &mut [T]) + Sync>(out: &mut [T], row: usize, f: F) {
    if row == 0 || out.is_empty() {
        return;
    }
    let height = out.len() / row;
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(MOST_THREADS);
    let threads = cores.min(out.len() / LEAST_BAND).max(1);
    if threads == 1 {
        f(0, out);
        return;
    }
    let band = height.div_ceil(threads);
    // each band in a slot of its own, so a band whose thread did not start is still here to fill
    let slots: Vec<Slot<T>> = out
        .chunks_mut(band * row)
        .enumerate()
        .map(|(i, c)| std::sync::Mutex::new(Some((i * band, c))))
        .collect();
    let job = |slot: &Slot<T>| {
        let taken = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((first, chunk)) = taken {
            f(first, chunk);
        }
    };
    std::thread::scope(|s| {
        for slot in &slots {
            if std::thread::Builder::new()
                .spawn_scoped(s, move || job(slot))
                .is_err()
            {
                job(slot);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_row_once_in_any_size() {
        for (w, h) in [
            (1, 1),
            (3, 1),
            (7, 5),
            (1000, 1000),
            (4096, 33),
            (1, 300_000),
        ] {
            let mut v = vec![0u32; w * h];
            super::rows(&mut v, w, |first, band| {
                for (r, line) in band.chunks_mut(w).enumerate() {
                    for (x, p) in line.iter_mut().enumerate() {
                        *p += ((first + r) * w + x) as u32 + 1;
                    }
                }
            });
            assert!(
                v.iter().enumerate().all(|(i, p)| *p == i as u32 + 1),
                "{w}x{h}"
            );
        }
    }
}
