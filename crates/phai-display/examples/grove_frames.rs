//! The bamboo grove in the wind, frame by frame, as raw pictures for a moving background elsewhere
//! (phai-os.monrak.net's welcome): `cargo run --release --example grove_frames -- W H FPS SECONDS OUT`.
//! OUT gets W*H*4 bytes per frame (B, G, R, A from the screen's 0xAARRGGBB), one after another.
//! The same grove and wind as Phai Desktop's login curtain (bamboo.rs), with nothing drawn over it.

use phai_display::bamboo::{Grove, Wind};
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 6 {
        eprintln!("usage: grove_frames W H FPS SECONDS OUT");
        std::process::exit(2);
    }
    let num = |i: usize, most: f32| -> f32 {
        let v: f32 = a[i].parse().unwrap_or_else(|_| {
            eprintln!("grove_frames: {} is not a number", a[i]);
            std::process::exit(2)
        });
        if !(v > 0.0 && v <= most) {
            eprintln!("grove_frames: {} is out of range (1..{most})", a[i]);
            std::process::exit(2)
        }
        v
    };
    let (w, h) = (num(1, 3840.0) as usize, num(2, 2160.0) as usize);
    let (fps, secs) = (num(3, 60.0), num(4, 60.0));
    let frames = (fps * secs).round() as usize;
    let mut grove = Grove::new_tinted(w, h, 0x5EED, phai_surface::look::Tint::NONE);
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[5]).unwrap_or_else(|e| {
        eprintln!("grove_frames: {}: {e}", a[5]);
        std::process::exit(1)
    }));
    let began = std::time::Instant::now();
    for i in 0..frames {
        let px = grove.frame(Wind { t: 20.0 + i as f32 / fps, strength: 1.0, seed: 7 });
        let mut bytes = Vec::with_capacity(px.len() * 4);
        for p in px {
            bytes.extend_from_slice(&p.to_le_bytes());
        }
        out.write_all(&bytes).expect("write a frame");
    }
    out.flush().expect("write the frames");
    eprintln!("grove_frames: {frames} frames of {w}x{h} in {:.1} s", began.elapsed().as_secs_f32());
}
