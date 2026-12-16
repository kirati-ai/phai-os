//! Odd input for every reader: each sample cut at every length, bytes changed at random, sizes
//! that ask for more than the limit. Each must give a picture or an error, never a panic, a hang
//! or a large allocation. Short by default (25 rounds a sample, seconds in debug); PHAI_FUZZ_ROUNDS=N for longer
//! rounds, which run best in release: `cargo test --release -p phai-image --test odd`.

use phai_image::{decode, decode_animation, decode_with, frames, info, Limits};

const SAMPLES: [&str; 20] = [
    "still.gif", "interlaced.gif", "transparent.gif", "anim.gif", "anim_patch.gif", "lossless.webp", "lossless_rgb_m0.webp", "lossless_pal.webp", "lossy.webp", "lossy_q10.webp",
    "lossy_alpha.webp", "lossy_alpha_q.webp", "anim_lossless.webp", "anim_mixed.webp", "anim.png", "anim_patch.png", "orient6.jpg", "orient8.png", "orient3.webp", "rgba8.png",
];

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Everything a program may ask of a file.
fn all(b: &[u8]) {
    let small = Limits { pixels: 64 * 64, frames: 8, all_pixels: 64 * 64 * 8 };
    let _ = decode(b);
    let _ = decode_with(b, &small);
    let _ = decode_animation(b, &small);
    if let Ok(f) = frames(b, &small) {
        for x in f.take(16) {
            let _ = x;
        }
    }
    let _ = info(b);
}

#[test]
fn cut_at_every_length() {
    for name in SAMPLES {
        let b = data(name);
        // every length up to 160 bytes (the headers), then every 29th, then the last few;
        // PHAI_FUZZ_ROUNDS asks for every length
        let every = std::env::var("PHAI_FUZZ_ROUNDS").is_ok();
        let mut n = 0;
        while n < b.len() {
            all(&b[..n]);
            n += if n < 160 || every || n + 8 >= b.len() { 1 } else { 29 };
        }
    }
}

#[test]
fn bytes_changed_at_random() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(25);
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for name in SAMPLES {
        let b = data(name);
        for _ in 0..rounds {
            let mut m = b.clone();
            for _ in 0..1 + next() % 8 {
                let at = (next() as usize) % m.len();
                m[at] = match next() % 4 {
                    0 => next() as u8,
                    1 => m[at] ^ (1 << (next() % 8)),
                    2 => 0xFF,
                    _ => 0,
                };
            }
            all(&m);
        }
    }
}

#[test]
fn sizes_past_the_limit_are_refused_before_memory() {
    let small = Limits { pixels: 100 * 100, ..Limits::default() };
    // a GIF screen of 65535 x 65535 with one 65535 x 65535 frame: 4 billion pixels asked
    let mut gif = b"GIF89a\xFF\xFF\xFF\xFF\x00\x00\x00".to_vec();
    gif.extend_from_slice(b"\x2C\x00\x00\x00\x00\xFF\xFF\xFF\xFF\x00\x02\x02\x4C\x01\x00\x3B");
    assert!(decode(&gif).is_err());
    // a VP8L header of 16384 x 16384, and a VP8X canvas of 2^24 x 2^24
    let mut vp8l = b"RIFF\x00\x00\x00\x00WEBPVP8L\x05\x00\x00\x00\x2F\xFF\xFF\xFF\x0F".to_vec();
    let n = vp8l.len() as u32 - 8;
    vp8l[4..8].copy_from_slice(&n.to_le_bytes());
    assert!(decode_with(&vp8l, &small).is_err());
    let vp8x = b"RIFF\x16\x00\x00\x00WEBPVP8X\x0A\x00\x00\x00\x02\x00\x00\x00\xFF\xFF\xFF\xFF\xFF\xFF";
    assert!(decode(vp8x).is_err());
    assert!(frames(vp8x, &Limits::default()).is_err());
    // a lossy picture larger than the caller allows
    assert!(decode_with(&data("lossy_photo.webp"), &small).is_err());
    assert!(decode_with(&data("lossy_photo.webp"), &Limits::default()).is_ok());
    // a PNG of 2^31 x 2^31 (the old reader allowed 32768 x 32768: 4 GiB)
    let mut png = data("rgb8.png");
    png[16..24].copy_from_slice(&[0, 0, 0x80, 0, 0, 0, 0x80, 0]);
    assert!(decode(&png).is_err());
    // an animation of more frames than allowed is refused whole; one frame at a time still works
    let few = Limits { frames: 2, ..Limits::default() };
    assert!(decode_animation(&data("anim.gif"), &few).is_err());
    assert_eq!(frames(&data("anim.gif"), &few).unwrap().count(), 4);
}
