//! Two screens of one card, each drawn and flipped on its own (Phai Kernel's tools/second-try.py looks at both from outside).
//!   two-screens list                 the connectors that have a screen
//!   two-screens stay SECONDS         a picture on each, flipped over and over; pulled out or not, it goes on
//!   two-screens follow SECONDS       the second one ended when it is pulled out, and opened when it is there
//! Each second it says how many pictures each took, and the other connectors with a screen. A pixel is a word of where it is, and of which screen.
#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use phai_drm::card::Screen;
    use std::time::{Duration, Instant};
    let how = std::env::args().nth(1).unwrap_or_default();
    let seconds = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(5);
    let mut one = Screen::open("/dev/dri/card0")?;
    if how == "list" {
        println!("first {} on {}, others {:?}", one.connector, one.crtc, one.others()?);
        return Ok(());
    }
    fn draw(s: &mut Screen, which: u32) {
        let (w, pitch) = (s.width, s.pitch);
        for (y, row) in s.draw_pixels().chunks_exact_mut(pitch).enumerate() {
            for (x, p) in row[..w * 4].chunks_exact_mut(4).enumerate() {
                p.copy_from_slice(&((x as u32 & 0xFFF) << 12 | y as u32 & 0xFFF ^ which * 0x800).to_le_bytes());
            }
        }
    }
    // Both buffers of a screen the same picture.
    fn ready(mut s: Screen, which: u32) -> std::io::Result<Screen> {
        s.flip_on()?;
        let all = (0, 0, s.width as i32, s.height as i32);
        for _ in 0..2 {
            draw(&mut s, which);
            s.present(all)?;
            s.wait_flip(1000);
        }
        println!("{}x{} on connector {}, CRTC {}, flipping: {}, {:?} mm", s.width, s.height, s.connector, s.crtc, s.flipping(), s.size_mm()?);
        Ok(s)
    }
    one = ready(one, 0)?;
    let mut two: Option<Screen> = None;
    let (began, mut second, mut n) = (Instant::now(), 0, [0u32; 2]);
    while began.elapsed() < Duration::from_secs(seconds) {
        let all = |s: &Screen| (0, 0, s.width as i32, s.height as i32);
        // Whichever is done goes on; neither waits for the other.
        if one.wait_flip(if two.is_some() { 2 } else { 20 }) {
            one.present(all(&one))?;
            n[0] += 1;
        }
        if let Some(t) = two.as_mut() {
            if t.wait_flip(2) {
                t.present(all(t))?;
                n[1] += 1;
            }
        }
        if began.elapsed().as_secs() >= second {
            second += 1;
            let there = one.others()?;
            println!("{:?} pictures, others {:?}", std::mem::take(&mut n), there);
            match there.first() {
                Some(&c) if two.is_none() => two = Some(ready(one.open_other(c)?, 1)?),
                None if how == "follow" => {
                    if let Some(t) = two.take() {
                        t.end();
                        println!("the second one ended");
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {}
