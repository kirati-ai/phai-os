//! บันทึกจอไผ่: the desktop's side of a film of the screen (main_record.rs joins it to the machine).
//!
//! Only phai-display has the screen, and only the person at the machine starts a film (a key, a menu, the program
//! panel): no program can ask for it, so none can film people unseen. What changed on the screen is copied here as it
//! is shown, and handed by a thread to `phai-capture`, which runs as the person and writes the file. The desktop never
//! waits for it: what has not been taken waits in memory up to a bound, and past that the film misses frames, never
//! the screen; what was missed is sent whole as soon as there is room.
//!
//! The card that says a film is being made ([`crate::record_mark`]) is not in the film: what it covers is kept.

use crate::canvas::Rect;
use phai_video_write::feed;
use std::io::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Free space a film leaves on the disk; under it the film ends by itself.
pub const LEAVE: u64 = 500 << 20;
/// The time told to the writer this often while nothing changes.
const TELL: Duration = Duration::from_millis(1000);

/// What `phai-capture` ends with when the disk is full.
pub const FULL: i32 = 3;

/// How much may wait in memory on a machine with `free` bytes of it to spare.
pub fn most(free: u64) -> usize {
    (free / 5).clamp(64 << 20, 1 << 30) as usize
}

/// A film's name beside a picture's: วิดีโอหน้าจอ and the time.
pub fn film_name(unix: i64) -> String {
    crate::shell::shot_name(unix).replacen("ภาพหน้าจอ", "วิดีโอหน้าจอ", 1).replace(".png", ".webm")
}

/// A film being made.
pub struct Recorder {
    /// The screen's size in its own pixels.
    size: (usize, usize),
    started: Instant,
    told: Instant,
    tx: Option<Sender<Vec<u8>>>,
    waiting: Arc<AtomicUsize>,
    most: usize,
    /// Shown and not handed on yet.
    missed: Rect,
    pub skipped: u32,
    /// Where the card stands, in the screen's pixels, and what is under it.
    card: Rect,
    under: Vec<u32>,
    done: Receiver<io::Result<i32>>,
    pub name: String,
}

impl Recorder {
    /// `to` takes the feed and `end` is asked, once it is closed, what came of it; both on a thread of their own.
    pub fn new<W: Write + Send + 'static>(size: (usize, usize), card: Rect, most: usize, name: String, mut to: W, end: impl FnOnce() -> io::Result<i32> + Send + 'static) -> Recorder {
        let (tx, rx) = channel::<Vec<u8>>();
        let (say, done) = channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let left = waiting.clone();
        std::thread::spawn(move || {
            let mut well = to.write_all(&feed::head(size.0 as u32, size.1 as u32));
            for v in rx {
                if well.is_ok() {
                    well = to.write_all(&v);
                }
                left.fetch_sub(v.len(), Ordering::Relaxed);
                // the writer is gone: the desktop is told at once, not when the person presses หยุด
                if well.is_err() {
                    break;
                }
            }
            drop(to);
            let _ = say.send(end());
        });
        let now = Instant::now();
        let card = card.intersect(&Rect::new(0, 0, size.0 as i32, size.1 as i32));
        Recorder { size, started: now, told: now, tx: Some(tx), waiting, most, missed: Rect::default(), skipped: 0, card, under: vec![0; (card.w.max(0) * card.h.max(0)) as usize], done, name }
    }

    pub fn on(&self) -> bool {
        self.tx.is_some()
    }

    pub fn seconds(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    pub fn card(&self) -> Rect {
        self.card
    }

    /// The screen's size when it began, in its own pixels.
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    fn ms(&self) -> u32 {
        self.started.elapsed().as_millis().min(u32::MAX as u128) as u32
    }

    fn give(&mut self, v: Vec<u8>) {
        self.waiting.fetch_add(v.len(), Ordering::Relaxed);
        if self.tx.as_ref().is_some_and(|t| t.send(v).is_err()) {
            self.tx = None;
        }
    }

    /// Before the card is drawn: what the part just drawn has under it.
    pub fn keep_under(&mut self, px: &[u32], drawn: Rect) {
        let r = drawn.intersect(&self.card);
        self.each_row(r, px.len(), |under, at, n, w| under.copy_from_slice(&px[at..at + n.min(w)]));
    }

    /// The same put back into a picture of the screen (the one kept under fading windows), or it would hold the card.
    pub fn put_under(&self, px: &mut [u32]) {
        let (w, c) = (self.size.0, self.card);
        for y in 0..c.h.max(0) as usize {
            let at = (c.y as usize + y) * w + c.x as usize;
            if let Some(to) = px.get_mut(at..at + c.w as usize) {
                to.copy_from_slice(&self.under[y * c.w as usize..][..c.w as usize]);
            }
        }
    }

    fn each_row(&mut self, r: Rect, len: usize, f: impl Fn(&mut [u32], usize, usize, usize)) {
        if r.is_empty() || len != self.size.0 * self.size.1 {
            return;
        }
        let (c, w) = (self.card, self.size.0);
        for y in r.y..r.bottom() {
            let at = y as usize * w + r.x as usize;
            let to = (y - c.y) as usize * c.w as usize + (r.x - c.x) as usize;
            f(&mut self.under[to..to + r.w as usize], at, r.w as usize, w);
        }
    }

    /// The part of the screen just shown, in its pixels (`hidden`: the screen asks for a secret now; nothing of it is
    /// taken, and it is taken whole when that is over).
    pub fn shown(&mut self, px: &[u32], changed: Rect, hidden: bool) {
        if !self.on() {
            return;
        }
        let all = Rect::new(0, 0, self.size.0 as i32, self.size.1 as i32);
        if hidden || px.len() != self.size.0 * self.size.1 {
            self.missed = all;
            return;
        }
        let r = self.missed.union(&changed).intersect(&all);
        if r.is_empty() {
            return;
        }
        if self.waiting.load(Ordering::Relaxed) + (r.w * r.h * 4) as usize > self.most {
            self.missed = r;
            self.skipped += 1;
            return;
        }
        self.missed = Rect::default();
        let mut v = feed::part_head(self.ms(), r.x as u16, r.y as u16, r.w as u16, r.h as u16);
        let w = self.size.0;
        let c = self.card.intersect(&r);
        for y in r.y..r.bottom() {
            let row = &px[y as usize * w + r.x as usize..][..r.w as usize];
            let from = v.len();
            v.extend(row.iter().flat_map(|p| p.to_le_bytes()));
            if y >= c.y && y < c.bottom() && !c.is_empty() {
                // the card's own pixels are not the screen's
                let under = &self.under[((y - self.card.y) * self.card.w + c.x - self.card.x) as usize..][..c.w as usize];
                let at = from + (c.x - r.x) as usize * 4;
                for (to, p) in v[at..at + under.len() * 4].chunks_exact_mut(4).zip(under) {
                    to.copy_from_slice(&p.to_le_bytes());
                }
            }
        }
        self.told = Instant::now();
        self.give(v);
    }

    /// Whether something shown still waits to be taken, and there is room for it now.
    pub fn behind(&self) -> bool {
        self.on() && !self.missed.is_empty() && self.waiting.load(Ordering::Relaxed) * 2 < self.most
    }

    /// The time told while nothing changes.
    pub fn turn(&mut self) {
        if self.on() && self.told.elapsed() >= TELL && self.missed.is_empty() {
            self.told = Instant::now();
            self.give(feed::time(self.ms()));
        }
    }

    /// Over: what waits is still written.
    pub fn stop(&mut self) {
        if self.on() {
            self.give(feed::end(self.ms()));
            self.tx = None;
        }
    }

    /// What came of it, once: the writer's own number (0 well, [`FULL`]), or that it could not be asked.
    pub fn result(&self) -> Option<Result<i32, String>> {
        match self.done.try_recv() {
            Ok(Ok(n)) => Some(Ok(n)),
            Ok(Err(e)) => Some(Err(e.to_string())),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the thread that hands the film on is gone".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_video_write::feed::{read, read_head, Msg};
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    struct Pipe(Arc<Mutex<Vec<u8>>>, Arc<Mutex<()>>);
    impl Write for Pipe {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            let _held = self.1.lock().unwrap();
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn wait(r: &Recorder) -> Result<i32, String> {
        for _ in 0..500 {
            if let Some(x) = r.result() {
                return x;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no word from the thread");
    }

    fn messages(p: &Pipe) -> Vec<Msg> {
        let b = p.0.lock().unwrap().clone();
        let mut r = &b[..];
        let (w, h) = read_head(&mut r).unwrap();
        std::iter::from_fn(|| read(&mut r, w, h).unwrap()).collect()
    }

    /// The card is on the screen and not in the film, whatever part is drawn again; a secret is in neither.
    #[test]
    fn the_film_has_neither_the_card_nor_a_secret() {
        const W: usize = 40;
        let card = Rect::new(25, 20, 15, 10);
        let p = Pipe::default();
        let mut r = Recorder::new((W, 30), card, 1 << 20, "x".into(), p.clone(), || Ok(0));
        let mut px = vec![1u32; W * 30];
        let whole = Rect::new(0, 0, W as i32, 30);
        let card_on = |px: &mut Vec<u32>| (20..30).for_each(|y| px[y * W + 25..y * W + 40].fill(0xCA4D));
        r.keep_under(&px, whole);
        card_on(&mut px);
        r.shown(&px, whole, false);
        // a part of what is under the card changes
        let some = Rect::new(20, 18, 10, 6);
        for y in 18..24 {
            px[y * W + 20..y * W + 30].fill(2);
        }
        r.keep_under(&px, some);
        card_on(&mut px);
        r.shown(&px, some, false);
        // the picture kept under fading windows loses the card too
        let mut kept = px.clone();
        r.put_under(&mut kept);
        assert!(!kept.contains(&0xCA4D));
        // a password asked for: nothing; then all of it again
        px[0] = 0x5EC2E7;
        r.shown(&px, whole, true);
        px[0] = 3;
        r.shown(&px, Rect::new(5, 5, 1, 1), false);
        r.stop();
        assert!(!r.on());
        assert_eq!(wait(&r), Ok(0));
        let m = messages(&p);
        let parts: Vec<(u16, u16, Vec<u32>)> = m
            .iter()
            .filter_map(|m| match m {
                Msg::Part { w, h, px, .. } => Some((*w, *h, px.chunks(4).map(|p| u32::from_le_bytes(p.try_into().unwrap())).collect())),
                _ => None,
            })
            .collect();
        assert_eq!(parts.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(), [(40, 30), (10, 6), (40, 30)]);
        assert!(parts.iter().all(|p| !p.2.contains(&0xCA4D) && !p.2.contains(&0x5EC2E7)));
        assert!(parts[1].2.iter().all(|&p| p == 2));
        assert!(matches!(m.last(), Some(Msg::End(_))));
    }

    /// A writer that does not keep up: the desktop goes on, memory stays bounded, and what was missed comes whole.
    #[test]
    fn what_cannot_be_taken_is_sent_later() {
        let p = Pipe::default();
        let held = p.1.clone();
        let stuck = held.lock().unwrap();
        let (w, h) = (100usize, 100usize);
        let mut r = Recorder::new((w, h), Rect::default(), 100_000, "x".into(), p.clone(), || Ok(0));
        for n in 0..20u32 {
            r.shown(&vec![n; w * h], Rect::new(0, n as i32, 100, 1 + n as i32), false);
        }
        r.shown(&vec![50; w * h], Rect::new(0, 0, 100, 100), false);
        r.shown(&vec![51; w * h], Rect::new(0, 0, 100, 100), false);
        r.shown(&vec![52; w * h], Rect::new(0, 0, 100, 100), false);
        assert!(r.skipped > 0);
        assert!(r.waiting.load(Ordering::Relaxed) <= 100_000);
        drop(stuck);
        for _ in 0..200 {
            if r.behind() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(r.behind());
        r.shown(&vec![52; w * h], Rect::default(), false);
        assert!(!r.behind());
        r.stop();
        assert_eq!(wait(&r), Ok(0));
        let m = messages(&p);
        let Some(Msg::Part { w: 100, h: 100, px, .. }) = m.iter().rev().nth(1) else { panic!("the last part is not whole") };
        assert!(px.chunks(4).all(|p| p == 52u32.to_le_bytes()));
    }

    /// The writer gone (a full disk): known without a press of หยุด.
    #[test]
    fn a_writer_that_ends_is_known() {
        struct Gone;
        impl Write for Gone {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut r = Recorder::new((10, 10), Rect::default(), 1 << 20, "x".into(), Gone, || Ok(FULL));
        r.shown(&[0; 100], Rect::new(0, 0, 10, 10), false);
        assert_eq!(wait(&r), Ok(FULL));
    }

    #[test]
    fn its_name_and_its_bounds() {
        assert_eq!(film_name(1_796_345_712), "วิดีโอหน้าจอ 2569-12-04 07.55.12.webm");
        assert_eq!(most(0), 64 << 20);
        assert_eq!(most(32 << 30), 1 << 30);
    }
}
