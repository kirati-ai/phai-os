//! Whether a picture is ever seen half drawn, and how evenly they come: run with nothing else on the screen, looked at from outside
//! (Phai Kernel's tools/flip-try.py takes QEMU's screen over and over).
//!   two-pictures whole SECONDS    every picture one colour, another than the last's: two colours on the screen are a tear
//!   two-pictures small SECONDS    one buffer, a square goes over it, only what changed said: more than one square is a rest left
//! Said at the end: how many, and the time from one to the next (least, middle, 99 of 100, most) in microseconds.
#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use std::time::{Duration, Instant};
    let how = std::env::args().nth(1).unwrap_or_default();
    let seconds = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(5);
    let mut s = phai_drm::card::Screen::open("/dev/dri/card0")?;
    if how != "small" {
        s.flip_on()?;
    }
    let (w, h, pitch) = (s.width as i32, s.height as i32, s.pitch);
    println!("{w}x{h}, flipping: {}", s.flipping());
    let fill = |to: &mut [u8], (x, y, w, h): (i32, i32, i32, i32), c: [u8; 4]| {
        for row in to.chunks_exact_mut(pitch).skip(y as usize).take(h as usize) {
            for p in row[x as usize * 4..][..w as usize * 4].chunks_exact_mut(4) {
                p.copy_from_slice(&c);
            }
        }
    };
    let (end, mut last, mut gaps, mut late) = (Instant::now() + Duration::from_secs(seconds), Instant::now(), Vec::new(), 0u32);
    let (mut n, mut old) = (0i32, (0, 0, 1, 1));
    while Instant::now() < end {
        if how == "small" {
            let now = (n * 7 % (w - 64), n * 5 % (h - 64), 64, 64);
            let back = s.draw_pixels();
            fill(back, (0, 0, w, h), [64, 64, 64, 0]);
            fill(back, now, [255, 255, 255, 0]);
            let (x, y) = (now.0.min(old.0), now.1.min(old.1));
            let r = (x, y, (now.0 + now.2).max(old.0 + old.2) - x, (now.1 + now.3).max(old.1 + old.3) - y);
            s.present(r)?;
            old = now;
        } else {
            let c = [n * 37 % 256, n * 91 % 256, n * 53 % 256, 0].map(|c| c as u8);
            fill(s.draw_pixels(), (0, 0, w, h), c);
            s.present((0, 0, w, h))?;
        }
        n += 1;
        while !s.wait_flip(1000) {
            late += 1;
            if late > 5 {
                println!("no word of a picture's coming");
                std::process::exit(1);
            }
        }
        gaps.push(last.elapsed().as_micros());
        last = Instant::now();
    }
    gaps.sort_unstable();
    let at = |k: usize| gaps[(gaps.len() - 1) * k / 100];
    println!("{n} pictures, {} {} {} {} us, {late} late", at(0), at(50), at(99), at(100));
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {}
