//! What the writer makes is read by `phai_video::vp9` and held against the writer's own picture of it, sample
//! for sample, and against the screen it was given.
use phai_video::vp9::Decoder;
use phai_video_write::vp9::Encoder;

struct Rng(u32);
impl Rng {
    fn next(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % n.max(1)
    }
}

struct Screen {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Screen {
    /// A soft wallpaper.
    fn new(w: usize, h: usize) -> Screen {
        let mut px = vec![0; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                px[(y * w + x) * 4..][..4].copy_from_slice(&[(60 + x * 90 / w) as u8, (90 + y * 120 / h) as u8, (20 + (x + y) * 60 / (w + h)) as u8, 0]);
            }
        }
        Screen { w, h, px }
    }

    /// A window with words in it, `k` of 256 clear over what is under it.
    fn window(&mut self, x: usize, y: usize, w: usize, h: usize, k: u32, seed: u32) {
        let mut r = Rng(seed);
        for j in y..(y + h).min(self.h) {
            for i in x..(x + w).min(self.w) {
                let word = (j - y) % 20 > 6 && (j - y) % 20 < 17 && r.next(3) == 0;
                let c = if word { [30u32, 30, 30] } else { [250, 248, 246] };
                let at = (j * self.w + i) * 4;
                for (p, c) in self.px[at..at + 3].iter_mut().zip(c) {
                    *p = ((*p as u32 * (256 - k) + c * k) >> 8) as u8;
                }
            }
        }
    }

    fn part(&self, x: usize, y: usize, w: usize, h: usize) -> Vec<u8> {
        (y..y + h).flat_map(|r| self.px[(r * self.w + x) * 4..][..w * 4].iter().copied()).collect()
    }
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let e: f64 = a.iter().zip(b).map(|(&a, &b)| (a as f64 - b as f64).powi(2)).sum::<f64>() / a.len() as f64;
    if e == 0.0 { 99.0 } else { 10.0 * (255.0 * 255.0 / e).log10() }
}

/// Writes the screen's state, reads it back, and says how near it is (luma) and how many bytes it took.
fn there_and_back(e: &mut Encoder, d: &mut Decoder, key: bool, what: &str) -> (f64, usize) {
    let (bytes, info) = e.packet(key);
    let frames = d.decode(&bytes).unwrap_or_else(|x| panic!("{what}: {x:?} ({info:?})"));
    assert_eq!(frames.len(), 1, "{what}");
    for p in 0..3 {
        let read: Vec<u8> = frames[0].planes[p].iter().map(|&v| v as u8).collect();
        let ours = e.plane(p);
        if let Some(i) = (0..ours.len()).find(|&i| read[i] != ours[i]) {
            let w = if p == 0 { e.size().0 as usize } else { e.size().0.div_ceil(2) as usize };
            panic!("{what}: plane {p} differs at {},{}: read {} ours {}", i % w, i / w, read[i], ours[i]);
        }
    }
    (psnr(&e.plane(0), &e.source(0)), bytes.len())
}

/// A window opening as on the desktop (growing, clearing), then words typed, then it closes: every size of
/// screen, every number of threads.
#[test]
fn a_reader_has_what_the_writer_has() {
    for (w, h, threads) in [(1920usize, 1080usize, 8usize), (1366, 768, 4), (641, 363, 2), (2560, 1440, 8), (17, 16, 1), (100, 70, 1)] {
        let mut e = Encoder::new(w as u32, h as u32).unwrap();
        e.set_threads(threads);
        let mut d = Decoder::new();
        let ground = Screen::new(w, h);
        assert!(e.put(0, 0, w, h, &ground.px));
        let (near, _) = there_and_back(&mut e, &mut d, false, &format!("{w}x{h} first"));
        assert!(near > 38.0, "{w}x{h} wallpaper {near:.1} dB");
        let steps = if w > 1000 { 6 } else { 12 };
        let mut last = ground.px.clone();
        for s in 1..=steps {
            let mut now = Screen { w, h, px: ground.px.clone() };
            let (ww, wh) = ((w / 2 * s / steps).max(1), (h / 2 * s / steps).max(1));
            now.window(w / 4 + (w / 4 - ww / 2), h / 4 + (h / 4 - wh / 2), ww, wh, (256 * s / steps) as u32, 5);
            assert!(e.put(0, 0, w, h, &now.px));
            let (near, _) = there_and_back(&mut e, &mut d, s == 3, &format!("{w}x{h} open {s}"));
            assert!(near > 32.0, "{w}x{h} open {s}: {near:.1} dB");
            last = now.px;
        }
        // nothing new: nothing but skipped blocks
        assert!(e.put(0, 0, w, h, &last));
        assert!(!e.has_change());
        let (_, size) = there_and_back(&mut e, &mut d, false, "still");
        assert!(size < 160 + w * h / 4000, "a still frame took {size} bytes");
        // a word typed: a few blocks alone
        let mut now = Screen { w, h, px: last };
        now.window(w / 3, h / 3, 12.min(w / 3), 20.min(h / 3), 256, 9);
        let (x, y, pw, ph) = (w / 3, h / 3, 12.min(w / 3), 20.min(h / 3));
        assert!(e.put(x, y, pw, ph, &now.part(x, y, pw, ph)));
        there_and_back(&mut e, &mut d, false, "typed");
    }
}

/// Noise of every kind at every fineness: the longest tokens, whole blacks beside whites.
#[test]
fn nothing_a_screen_shows_breaks_it() {
    let (w, h) = (200usize, 136usize);
    let mut r = Rng(3);
    for q in [1u8, 2, 20, 90, 255] {
        let mut e = Encoder::new(w as u32, h as u32).unwrap();
        e.set_quality(q);
        let mut d = Decoder::new();
        for n in 0..12 {
            let kind = r.next(4);
            let (x, y) = (r.next(w as u32) as usize, r.next(h as u32) as usize);
            let (pw, ph) = (1 + r.next((w - x) as u32) as usize, 1 + r.next((h - y) as u32) as usize);
            let px: Vec<u8> = (0..pw * ph * 4)
                .map(|i| match kind {
                    0 => r.next(256) as u8,
                    1 => if r.next(2) == 0 { 0 } else { 255 },
                    2 => if (i / 4 / 8 + i / 4 / pw / 8) % 2 == 0 { 0 } else { 255 },
                    _ => 255,
                })
                .collect();
            assert!(e.put(x, y, pw, ph, &px));
            there_and_back(&mut e, &mut d, n == 7, &format!("q {q}, {n}, kind {kind}"));
        }
    }
}

/// What is not inside the screen is not taken, and no size is made that a film cannot have.
#[test]
fn what_does_not_fit_is_refused() {
    assert!(Encoder::new(0, 10).is_none());
    assert!(Encoder::new(9000, 100).is_none());
    let mut e = Encoder::new(64, 48).unwrap();
    assert!(!e.put(60, 0, 8, 1, &[0; 32]));
    assert!(!e.put(0, 48, 1, 1, &[0; 4]));
    assert!(!e.put(0, 0, 2, 2, &[0; 15]));
    assert!(!e.put(0, 0, 0, 2, &[]));
    assert!(!e.put(usize::MAX, 0, 2, 1, &[0; 8]));
    assert!(e.put(63, 47, 1, 1, &[9; 4]));
}
