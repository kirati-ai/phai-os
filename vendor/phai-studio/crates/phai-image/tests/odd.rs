//! Odd input for every reader: each sample cut at every length, bytes changed at random, sizes
//! that ask for more than the limit. Each must give a picture or an error, never a panic, a hang
//! or a large allocation. Short by default (25 rounds a sample, seconds in debug); PHAI_FUZZ_ROUNDS=N for longer
//! rounds, which run best in release: `cargo test --release -p phai-image --test odd`.

use phai_image::{decode, decode_animation, decode_with, frames, info, Limits};

const SAMPLES: [&str; 67] = [
    "still.gif", "interlaced.gif", "transparent.gif", "anim.gif", "anim_patch.gif", "lossless.webp", "lossless_rgb_m0.webp", "lossless_pal.webp", "lossy.webp", "lossy_q10.webp",
    "lossy_alpha.webp", "lossy_alpha_q.webp", "anim_lossless.webp", "anim_mixed.webp", "anim.png", "anim_patch.png", "orient6.jpg", "orient8.png", "orient3.webp", "rgba8.png",
    // the kinds PictureBox opened through Windows (tests/wic.rs)
    "w_rle4.bmp", "w_565.bmp", "w_core.bmp", "w_and.ico", "w_bmp.ico", "w_lzw_pred.tif", "w_packbits.tif", "w_g3.tif", "w_g4.tif", "w_jpeg.tif", "w_planar.tif", "w_tiles.tif",
    "w_dxt5.dds", "w_cmyk.jpg",
    // JPEG XR: each way of coding Windows' encoder offers
    "w_lossless.jxr", "w_q10.jxr", "w_ss1.jxr", "w_ss2.jxr", "w_tiles.jxr", "w_alpha_q.jxr", "w_alpha_il.jxr", "w_bgr565.jxr", "w_rgb48.jxr", "w_cmyk.jxr",
    "w_spatial_tiles.jxr", "w_spatial_alpha_il.jxr",
    // the small (lossy) ones: every length of each is tried
    "w_hdr_half_q.jxr", "w_hdr_float_q.jxr", "w_hdr_float_prgba_q.jxr", "w_hdr_fixed32_q.jxr", "w_hdr_fixed16_q.jxr", "w_hdr_rgbe_q.jxr", "w_nc4a_q.jxr", "w_ycc420.jxr", "w_ycc444_alpha.jxr",
    // a profile of each kind: tables, a matrix in WebP, PNG's cICP in narrow range
    "icc_mab_matrix.png",
    "icc_p3_para.webp",
    "png_cicp_narrow.png",
    // DNG: lossless JPEG in tiles, packed 12 bits big-endian, floats, opcodes, a profile, the preview
    "dng_grbg_ljpeg.dng", "dng_gbrg_ljpeg6.dng", "dng_bggr12_be.dng", "dng_float16.dng", "dng_opcodes.dng", "dng_identity_profile.dng", "dng_preview.dng",
    // AVIF: a grid of 2 x 2 tiles in idat, its alpha a grid too, premultiplied, turned
    "avif_grid_alpha.avif",
    // HEIC: the same in HEVC (10 bits), turned
    "heic_grid_alpha.heic",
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
    // BMP, TIFF, DDS and ICO headers asking for 2^31 x 2^31, refused before memory
    let mut bmp = data("w_24bit.bmp");
    bmp[18..26].copy_from_slice(&[0, 0, 0, 0x7F, 0, 0, 0, 0x7F]);
    assert!(decode(&bmp).is_err());
    let mut dds = data("w_dxt1.dds");
    dds[12..20].copy_from_slice(&[0, 0, 0, 0x7F, 0, 0, 0, 0x7F]);
    assert!(decode(&dds).is_err());
    let tif = data("w_none.tif");
    let ifd = u32::from_le_bytes(tif[4..8].try_into().unwrap()) as usize;
    let mut big = tif.clone();
    for e in 0..u16::from_le_bytes([tif[ifd], tif[ifd + 1]]) as usize {
        let at = ifd + 2 + 12 * e;
        if matches!(u16::from_le_bytes([tif[at], tif[at + 1]]), 256 | 257) {
            big[at + 2..at + 12].copy_from_slice(&[4, 0, 1, 0, 0, 0, 0, 0, 0, 0x7F]);
        }
    }
    assert!(decode(&big).is_err());
    // a DNG whose IFDs ask for 2^31 x 2^31 (the raw and the thumbnail), and one larger than the
    // caller allows: refused before memory
    let dng = data("dng_rggb16.dng");
    let mut huge = dng.clone();
    let mut at = 0;
    while let Some(p) = dng[at..].windows(8).position(|w| w == [0, 1, 4, 0, 1, 0, 0, 0] || w == [1, 1, 4, 0, 1, 0, 0, 0]) {
        // ImageWidth (256) and ImageLength (257) as LONG, count 1: their values made 2^31 - 1
        let e = at + p;
        huge[e + 8..e + 12].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0x7F]);
        at = e + 1;
    }
    assert!(decode(&huge).is_err(), "the raw and the thumbnail both refused before memory");
    assert!(phai_image::dng::render(&dng, 20 * 20).is_err());
    assert!(phai_image::dng::render(&dng, phai_image::MOST_PIXELS).is_ok());
    assert!(decode_with(&data("w_g4.tif"), &Limits { pixels: 100 * 100, ..Limits::default() }).is_err());
    let mut ico = data("w_bmp.ico");
    let dib = u32::from_le_bytes(ico[18..22].try_into().unwrap()) as usize;
    ico[dib + 4..dib + 12].copy_from_slice(&[0, 0, 0, 0x7F, 0, 0, 0, 0x7F]);
    let _ = decode(&ico); // the other picture of the file may still be read, never the huge one
    // a JPEG XR codestream of 65536 x 65536 or 2^32 x 2^32 (WIDTH_MINUS1 and HEIGHT_MINUS1 all
    // ones, 16 bits each in a short header), and one larger than the caller allows
    let jxr = data("w_q50.jxr");
    let at = jxr.windows(8).position(|w| w == b"WMPHOTO\0").unwrap();
    let mut huge = jxr.clone();
    let sizes = if huge[at + 10] & 0x80 != 0 { 4 } else { 8 };
    huge[at + 12..at + 12 + sizes].fill(0xFF);
    assert!(decode(&huge).is_err());
    assert!(decode_with(&jxr, &Limits { pixels: 32 * 32, ..Limits::default() }).is_err());
    // an animation of more frames than allowed is refused whole; one frame at a time still works
    let few = Limits { frames: 2, ..Limits::default() };
    assert!(decode_animation(&data("anim.gif"), &few).is_err());
    assert_eq!(frames(&data("anim.gif"), &few).unwrap().count(), 4);
}
