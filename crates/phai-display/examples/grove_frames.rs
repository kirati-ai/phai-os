//! The bamboo grove in the wind, frame by frame, as raw pictures for a moving background elsewhere
//! (phai-os.monrak.net's welcome): `cargo run --release --example grove_frames -- W H FPS SECONDS OUT [THEME]`.
//! THEME is one of Phai OS's themes by id (the twelve of look::PRESETS: grove, morning, ocean, sky, sunset, dawn, royal, queen, graphite, mist, lotus, bloom),
//! the grove recoloured as the desktop does it; left out, the grove's own green.
//! OUT gets W*H*4 bytes per frame (B, G, R, A from the screen's 0xAARRGGBB), one after another; OUT `-` is
//! standard output.
//! The same grove and wind as Phai Desktop's login curtain (bamboo.rs), with nothing drawn over it.

use phai_display::bamboo::{Grove, Wind};
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 6 && a.len() != 7 {
        eprintln!("usage: grove_frames W H FPS SECONDS OUT [THEME]");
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
    let tint = match a.get(6) {
        None => phai_surface::look::Tint::NONE,
        Some(id) => match phai_surface::look::PRESETS.iter().find(|p| p.id == id.as_str()) {
            Some(p) => phai_surface::look::Tint::new(p.hue, p.sat, p.light),
            None => {
                let ids: Vec<&str> = phai_surface::look::PRESETS.iter().map(|p| p.id).collect();
                eprintln!("grove_frames: no theme {id} (one of {})", ids.join(", "));
                std::process::exit(2)
            }
        },
    };
    let mut grove = Grove::new_tinted(w, h, 0x5EED, tint);
    // OUT `-`: the frames to standard output, for an encoder reading them as they come (no 1.6 GB file on the disk)
    let file: Box<dyn Write> = if a[5] == "-" {
        Box::new(std::io::stdout().lock())
    } else {
        Box::new(std::fs::File::create(&a[5]).unwrap_or_else(|e| {
            eprintln!("grove_frames: {}: {e}", a[5]);
            std::process::exit(1)
        }))
    };
    let mut out = std::io::BufWriter::with_capacity(1 << 20, file);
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
