//! GIF, WebP and APNG against what the reference programs decode the same files to
//! (tests/data/make_more.py: Pillow 12.3, libwebp underneath for WebP).

use phai_image::{decode, decode_animation, Limits};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// How two RGBA pictures differ: pixels whose alpha differs, whose colour differs where it can
/// be seen, and the largest difference in a colour that can be seen. Colour under alpha 0 is not
/// compared (Pillow keeps the palette's colour there, browsers 0).
fn differ(got: &[u8], want: &[u8]) -> (usize, usize, u8) {
    assert_eq!(got.len(), want.len(), "sizes");
    let (mut a, mut c, mut peak) = (0, 0, 0u8);
    for (g, w) in got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0) {
        if g[3] != w[3] {
            a += 1;
        }
        if w[3] > 0 && g[..3] != w[..3] {
            c += 1;
            for k in 0..3 {
                peak = peak.max(g[k].abs_diff(w[k]));
            }
        }
    }
    (a, c, peak)
}

fn still(file: &str, want: &str) -> (usize, usize, u8) {
    let img = decode(&data(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    let d = differ(&img.rgba, &data(want));
    eprintln!("{file}: {}x{}, alpha differs {}, colour differs {}, largest {}", img.width, img.height, d.0, d.1, d.2);
    d
}

fn moving(file: &str, want: &str) -> Vec<(usize, usize, u8)> {
    let a = decode_animation(&data(file), &Limits::default()).unwrap_or_else(|e| panic!("{file}: {e}"));
    let r = data(want);
    let size = a.width * a.height * 4;
    assert_eq!(r.len() % (size + 4), 0, "{file}: reference size");
    let n = r.len() / (size + 4);
    assert_eq!(a.frames.len(), n, "{file}: frames");
    let mut out = Vec::new();
    for (i, (f, rf)) in a.frames.iter().zip(r.chunks_exact(size + 4)).enumerate() {
        let delay = u32::from_le_bytes([rf[0], rf[1], rf[2], rf[3]]);
        let d = differ(&f.image.rgba, &rf[4..]);
        eprintln!("{file} frame {i}: delay {} (reference {delay}), alpha differs {}, colour differs {}, largest {}", f.delay_ms, d.0, d.1, d.2);
        assert_eq!(f.delay_ms, delay, "{file} frame {i}: delay");
        out.push(d);
    }
    out
}

#[test]
fn gif_matches_the_reference() {
    assert_eq!(still("still.gif", "still_gif.rgba"), (0, 0, 0));
    assert_eq!(still("interlaced.gif", "still_gif.rgba"), (0, 0, 0));
    assert_eq!(still("transparent.gif", "transparent_gif.rgba"), (0, 0, 0));
    for d in moving("anim.gif", "anim_gif.frames").into_iter().chain(moving("anim_patch.gif", "anim_patch_gif.frames")) {
        assert_eq!(d, (0, 0, 0));
    }
    let b = data("anim_patch.gif");
    let f = phai_image::frames(&b, &Limits::default()).unwrap();
    assert_eq!((f.loops, f.count), (4, 5), "NETSCAPE2.0's 3 is played 4 times");
}

#[test]
fn webp_lossless_matches_libwebp() {
    for (f, r) in [("lossless.webp", "lossless_webp.rgba"), ("lossless_rgb_m0.webp", "lossless_rgb_m0_webp.rgba"), ("lossless_pal.webp", "lossless_pal_webp.rgba"), ("lossless_photo.webp", "lossless_photo_webp.rgba")] {
        let img = decode(&data(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
        assert!(img.rgba == data(r), "{f}: {:?}", differ(&img.rgba, &data(r)));
    }
}

#[test]
fn webp_lossy_matches_libwebp() {
    for (f, r) in [("lossy.webp", "lossy_webp.rgba"), ("lossy_photo.webp", "lossy_photo_webp.rgba"), ("lossy_q10.webp", "lossy_q10_webp.rgba"), ("lossy_q100.webp", "lossy_q100_webp.rgba"), ("lossy_alpha.webp", "lossy_alpha_webp.rgba"), ("lossy_alpha_q.webp", "lossy_alpha_q_webp.rgba")] {
        assert_eq!(still(f, r), (0, 0, 0), "{f}");
    }
}

#[test]
fn webp_animation_matches_libwebp() {
    for d in moving("anim_lossless.webp", "anim_lossless_webp.frames").into_iter().chain(moving("anim_mixed.webp", "anim_mixed_webp.frames")) {
        assert_eq!(d, (0, 0, 0));
    }
}

#[test]
fn apng_matches_the_reference() {
    for d in moving("anim.png", "anim_png.frames").into_iter().chain(moving("anim_patch.png", "anim_patch_png.frames")) {
        assert_eq!(d, (0, 0, 0));
    }
}

#[test]
fn orientation_and_icc_are_read() {
    let icc = data("srgb.icc");
    for (f, o) in [("orient6.jpg", 6), ("orient8.png", 8), ("orient3.webp", 3)] {
        let i = phai_image::info(&data(f));
        assert_eq!(i.orientation, o, "{f}");
        assert_eq!(i.icc.as_deref(), Some(&icc[..]), "{f}: the ICC profile, whole");
    }
    assert_eq!(phai_image::info(&data("rgb8.png")), phai_image::Info { orientation: 1, icc: None });
    assert_eq!(phai_image::info(&data("still.gif")).orientation, 1);
    // turned upright: 6 is a quarter clockwise, 3 a half, 8 a quarter back
    let img = decode(&data("rgb8.png")).unwrap();
    assert_eq!(phai_image::oriented(&img, 6), phai_image::rotate(&img));
    assert_eq!(phai_image::oriented(&img, 3), phai_image::rotate(&phai_image::rotate(&img)));
    assert_eq!(phai_image::oriented(&phai_image::oriented(&img, 6), 8), img);
    assert_eq!(phai_image::oriented(&phai_image::oriented(&img, 5), 5), img, "transposed twice");
    assert_eq!(phai_image::oriented(&img, 1), img);
    assert_eq!(phai_image::oriented(&img, 200), img, "not one of the eight: as it is");
}
