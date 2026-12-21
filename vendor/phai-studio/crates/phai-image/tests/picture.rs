//! `picture_stored`, the way Phai Browser's Servo reads every web picture (blueprint-rust ช5), fed
//! odd input: each kind it reads (PNG and APNG, JPEG baseline, progressive, 4:2:0, restarts and
//! CMYK, GIF, WebP still and moving, BMP, ICO, AVIF), its bytes changed, cut, repeated and spliced.
//! Each input must give a picture or an error: never a panic (not even one a reader catches
//! itself, as phai-av1 does for its tiles), never a hang, never a picture or frame larger than
//! the limits, every frame the canvas's size.
//!
//! Short by default (a few seconds in debug). Longer and wider, best in release:
//! - `PHAI_FUZZ_ROUNDS=N`: N mutations of each seed (default 12);
//! - `PHAI_IMAGE_FUZZ_DIR=<folder>`: every picture under it is a seed too (e.g. Servo's
//!   tests/wpt/tests: the web's own test pictures), files up to 256 KiB;
//! - `PHAI_IMAGE_FUZZ_SECONDS=S`: how long one input may take before it counts as a hang (default 20).
//!
//! An input that fails is written to the temporary folder (its path is in the failure) so it can
//! be kept in tests/fuzz/ with a test of its own.

use phai_image::{picture_stored, Limits, Picture};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

const SEEDS: [&str; 33] = [
    // JPEG: grey, progressive, 4:2:2 with restarts, 4:2:0, 4:4:4, EXIF-turned, Adobe CMYK
    "gray.jpg", "progressive.jpg", "q80_422_restart.jpg", "q90_420.jpg", "q95_444.jpg", "orient6.jpg", "w_cmyk.jpg",
    // PNG: RGBA, Adam7, 16-bit, palette of 4 bits, 1-bit grey, APNG (whole and patched), EXIF, cICP
    "rgba8.png", "interlaced.png", "gray16.png", "pal4.png", "gray1.png", "anim.png", "anim_patch.png", "orient8.png", "png_cicp_narrow.png",
    // GIF: still, interlaced, moving, patched, transparent
    "still.gif", "interlaced.gif", "anim.gif", "anim_patch.gif", "transparent.gif",
    // WebP: lossless, lossy, lossy with alpha, moving (lossless and mixed), EXIF-turned
    "lossless.webp", "lossy.webp", "lossy_alpha.webp", "anim_lossless.webp", "anim_mixed.webp", "orient3.webp",
    // BMP, ICO (an AND mask, a PNG inside), AVIF (a grid with alpha)
    "w_8bit.bmp", "w_rle4.bmp", "w_v5alpha.bmp", "w_and.ico", "w_png.ico", "avif_grid_alpha.avif",
];

/// The kinds the bridge hands to phai-image (Servo's pixels/phai.rs: what image-rs's sniffer knows, and AVIF).
const KINDS: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "avif"];

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn var(name: &str) -> Option<usize> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

/// Every picture under `dir` of a kind the bridge reads, up to 256 KiB, in a fixed order.
fn pictures_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            pictures_under(&p, out);
        } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
            && p.metadata().is_ok_and(|m| m.len() <= 256 * 1024)
        {
            out.push(p);
        }
    }
}

/// Reads `b` as the browser does and checks what comes out against `limits`.
fn read_as_the_browser(b: &[u8], limits: &Limits) -> Result<(), String> {
    match picture_stored(b, limits) {
        Err(_) => Ok(()),
        Ok(Picture::Still(img)) => {
            if img.width * img.height > limits.pixels {
                return Err(format!("still {}x{} past {} pixels", img.width, img.height, limits.pixels));
            }
            if img.rgba.len() != img.width * img.height * 4 {
                return Err(format!("still {}x{} with {} bytes", img.width, img.height, img.rgba.len()));
            }
            Ok(())
        }
        Ok(Picture::Moving(frames)) => {
            let (w, h) = (frames.width(), frames.height());
            if w * h > limits.pixels {
                return Err(format!("canvas {w}x{h} past {} pixels", limits.pixels));
            }
            // as the bridge: frame by frame until an error or the end (at most 64 here)
            for f in frames.take(64) {
                let Ok(f) = f else { break };
                if f.image.width != w || f.image.height != h || f.image.rgba.len() != w * h * 4 {
                    return Err(format!("frame {}x{} ({} bytes) on a {w}x{h} canvas", f.image.width, f.image.height, f.image.rgba.len()));
                }
            }
            Ok(())
        }
    }
}

/// Every panic of this test's threads, caught or not.
static PANICS: AtomicUsize = AtomicUsize::new(0);

/// [`read_as_the_browser`] under both the browser's limits and small ones, on its own thread: a
/// panic, a hang past `seconds` or a broken limit fails the test, the input kept in the temporary folder.
fn check(b: Vec<u8>, what: &str, seconds: u64) {
    let (tx, rx) = mpsc::channel();
    let input = b.clone();
    let panics = PANICS.load(Ordering::SeqCst);
    let worker = std::thread::spawn(move || {
        let web = Limits { pixels: phai_image::MOST_PIXELS, frames: 100_000, all_pixels: 1 << 28 };
        let small = Limits { pixels: 64 * 64, frames: 8, all_pixels: 64 * 64 * 8 };
        let r = read_as_the_browser(&input, &web).and_then(|_| read_as_the_browser(&input, &small));
        let _ = tx.send(r);
    });
    let keep = |why: &str| -> ! {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for x in &b {
            hash = (hash ^ *x as u64).wrapping_mul(0x100_0000_01b3);
        }
        let path = std::env::temp_dir().join(format!("phai-image-picture-{hash:016x}.bin"));
        let _ = std::fs::write(&path, &b);
        panic!("{what}: {why}; the input is kept in {}", path.display());
    };
    match rx.recv_timeout(Duration::from_secs(seconds)) {
        Ok(Ok(())) => {
            let _ = worker.join();
            if PANICS.load(Ordering::SeqCst) != panics {
                keep("panicked inside a reader (caught there)");
            }
        }
        Ok(Err(e)) => keep(&e),
        Err(mpsc::RecvTimeoutError::Timeout) => keep(&format!("no answer in {seconds} s (a hang)")),
        Err(mpsc::RecvTimeoutError::Disconnected) => keep("panicked"),
    }
}

#[test]
fn picture_stored_takes_odd_input() {
    let rounds = var("PHAI_FUZZ_ROUNDS").unwrap_or(12);
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        PANICS.fetch_add(1, Ordering::SeqCst);
        default_hook(info);
    }));
    let seconds = var("PHAI_IMAGE_FUZZ_SECONDS").unwrap_or(20) as u64;
    let mut seeds: Vec<(String, Vec<u8>)> = SEEDS.iter().map(|n| (n.to_string(), data(n))).collect();
    if let Ok(dir) = std::env::var("PHAI_IMAGE_FUZZ_DIR") {
        let mut found = Vec::new();
        pictures_under(Path::new(&dir), &mut found);
        eprintln!("picture: {} seeds under {dir}", found.len());
        for p in found {
            if let Ok(b) = std::fs::read(&p) {
                seeds.push((p.display().to_string(), b));
            }
        }
    }
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let all: Vec<Vec<u8>> = seeds.iter().map(|s| s.1.clone()).collect();
    for (name, b) in &seeds {
        check(b.clone(), name, seconds);
        if b.is_empty() {
            continue;
        }
        for round in 0..rounds {
            let mut m = b.clone();
            for _ in 0..1 + next() % 4 {
                if m.is_empty() {
                    break;
                }
                let at = (next() as usize) % m.len();
                match next() % 8 {
                    // a byte: any, a bit flipped, a marker's 0xFF, zero
                    0 => m[at] = next() as u8,
                    1 => m[at] ^= 1 << (next() % 8),
                    2 => m[at] = 0xFF,
                    3 => m[at] = 0,
                    // a size or a count made large: four bytes of 0xFF or 0x7F
                    4 => {
                        let v = if next() % 2 == 0 { 0xFF } else { 0x7F };
                        for x in m.iter_mut().skip(at).take(4) {
                            *x = v;
                        }
                    }
                    // cut short
                    5 => m.truncate(at.max(1)),
                    // a piece repeated where it is (a chunk or a frame twice)
                    6 => {
                        let len = 1 + (next() as usize) % 64.min(m.len() - at);
                        let piece = m[at..at + len].to_vec();
                        m.splice(at..at, piece);
                    }
                    // a piece of another seed spliced in
                    _ => {
                        let other = &all[(next() as usize) % all.len()];
                        if !other.is_empty() {
                            let from = (next() as usize) % other.len();
                            let len = 1 + (next() as usize) % 64.min(other.len() - from);
                            m.splice(at..at, other[from..from + len].iter().copied());
                        }
                    }
                }
            }
            check(m, &format!("{name}, round {round}"), seconds);
        }
    }
}
