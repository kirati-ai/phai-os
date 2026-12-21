//! How fast each reader is, in million pixels a second. Not run by default; measure in release:
//! `cargo test --release -p phai-image --test speed -- --ignored --nocapture`. PHAI_IMAGE_SPEED_DIR
//! names a folder of larger pictures to measure too; a picture there with `NAME.rgba` beside it
//! (what the reference program decoded it to) is checked against it first.

use std::time::Instant;

#[test]
#[ignore]
fn megapixels_a_second() {
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(dir) = std::env::var("PHAI_IMAGE_SPEED_DIR") {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x != "rgba") {
                files.push(p);
            }
        }
    }
    for name in ["lossy_photo.webp", "lossy_q100.webp", "lossy_alpha.webp", "lossless_photo.webp", "lossless.webp", "anim_patch.gif", "still.gif", "anim.png", "rgb8.png", "q90_420.jpg", "progressive.jpg"] {
        files.push(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR")).into());
    }
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let b = std::fs::read(&path).unwrap();
        if let Ok(want) = std::fs::read(path.with_extension(format!("{}.rgba", path.extension().unwrap().to_string_lossy()))) {
            assert!(phai_image::decode(&b).unwrap().rgba == want, "{name}: differs from the reference");
            println!("{name}: the same as the reference");
        }
        let limits = phai_image::Limits::default();
        let start = Instant::now();
        let (mut pixels, mut rounds) = (0usize, 0);
        while start.elapsed().as_millis() < 700 {
            for f in phai_image::frames(&b, &limits).unwrap() {
                let f = f.unwrap();
                pixels += f.image.width * f.image.height;
            }
            rounds += 1;
        }
        let s = start.elapsed().as_secs_f64();
        println!("{name}: {:.1} MPixel/s ({rounds} rounds)", pixels as f64 / s / 1e6);
    }
}

/// A DNG of a camera's size (6016 × 4016, 24 million pixels, 14 bits in 16, RGGB) with a hue and
/// saturation map of 90 × 30, a tone curve and a GainMap: how long rendering it takes.
#[test]
#[ignore]
fn dng_of_a_camera_size() {
    let (w, h) = (6016u32, 4016u32);
    let mut tags: Vec<(u16, u16, Vec<u8>)> = Vec::new();
    let short = |v: &[u16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let long = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let srat = |v: &[f64]| {
        v.iter()
            .flat_map(|x| {
                [
                    ((x * 10000.0).round() as i32).to_le_bytes(),
                    10000i32.to_le_bytes(),
                ]
                .concat()
            })
            .collect::<Vec<u8>>()
    };
    let float = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    // the mosaic: smooth colours with fine detail
    let mut pixels = Vec::with_capacity((w * h * 2) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = 600.0
                + 6000.0 * (1.0 + ((x as f32) * 0.003).sin() * ((y as f32) * 0.002).cos())
                + 300.0 * ((x ^ y) & 31) as f32;
            pixels.extend_from_slice(&(v as u16).to_le_bytes());
        }
    }
    let mut hsv = Vec::new();
    for hue in 0..90 {
        for sat in 0..30 {
            hsv.extend_from_slice(&[
                ((hue as f32) * 0.1).sin() * 3.0,
                1.0 + 0.05 * (sat as f32 / 29.0),
                1.0,
            ]);
        }
    }
    let curve: Vec<f32> = (0..=32)
        .flat_map(|i| {
            let x = i as f32 / 32.0;
            [x, (x * (2.0 - x)).sqrt().min(1.0)]
        })
        .collect();
    let mut gm = Vec::new();
    for v in [0u32, 0, h, w, 0, 1, 1, 1, 9, 9] {
        gm.extend_from_slice(&v.to_be_bytes());
    }
    for v in [0.125f64, 0.125, 0.0, 0.0] {
        gm.extend_from_slice(&v.to_be_bytes());
    }
    gm.extend_from_slice(&1u32.to_be_bytes());
    for i in 0..81 {
        gm.extend_from_slice(&(1.0f32 + (i % 9) as f32 * 0.02).to_be_bytes());
    }
    let mut list2 = 1u32.to_be_bytes().to_vec();
    for v in [9u32, 0x0103_0000, 0, gm.len() as u32] {
        list2.extend_from_slice(&v.to_be_bytes());
    }
    list2.extend_from_slice(&gm);
    tags.push((256, 4, long(&[w])));
    tags.push((257, 4, long(&[h])));
    tags.push((258, 3, short(&[16])));
    tags.push((259, 3, short(&[1])));
    tags.push((262, 3, short(&[32803])));
    tags.push((273, 4, vec![])); // the strip's offset, filled below
    tags.push((274, 3, short(&[1])));
    tags.push((277, 3, short(&[1])));
    tags.push((278, 4, long(&[h])));
    tags.push((279, 4, long(&[w * h * 2])));
    tags.push((33421, 3, short(&[2, 2])));
    tags.push((33422, 1, vec![0, 1, 1, 2]));
    tags.push((50706, 1, vec![1, 4, 0, 0]));
    tags.push((50714, 3, short(&[512])));
    tags.push((50717, 3, short(&[16383])));
    tags.push((
        50721,
        10,
        srat(&[
            0.6722, -0.0635, -0.0963, -0.4287, 1.2460, 0.2028, -0.0908, 0.2162, 0.5668,
        ]),
    ));
    tags.push((50728, 10, srat(&[0.47, 1.0, 0.62])));
    tags.push((50730, 10, srat(&[0.5])));
    tags.push((50778, 3, short(&[21])));
    tags.push((50937, 4, long(&[90, 30, 1])));
    tags.push((50938, 11, float(&hsv)));
    tags.push((50940, 11, float(&curve)));
    tags.push((51009, 7, list2));
    // header, the values that do not fit in an entry, the strip, then the IFD
    let mut f = b"II*\0\0\0\0\0".to_vec();
    let mut at = Vec::new();
    for (_, _, v) in &tags {
        if v.len() > 4 {
            at.push(f.len() as u32);
            f.extend_from_slice(v);
            if f.len() % 2 == 1 {
                f.push(0);
            }
        } else {
            at.push(0);
        }
    }
    let strip = f.len() as u32;
    f.extend_from_slice(&pixels);
    let ifd = f.len() as u32;
    f[4..8].copy_from_slice(&ifd.to_le_bytes());
    f.extend_from_slice(&(tags.len() as u16).to_le_bytes());
    for (i, (tag, kind, v)) in tags.iter().enumerate() {
        let size = match kind {
            1 | 7 => 1,
            3 => 2,
            4 | 11 => 4,
            _ => 8,
        };
        let v = if *tag == 273 {
            strip.to_le_bytes().to_vec()
        } else {
            v.clone()
        };
        f.extend_from_slice(&tag.to_le_bytes());
        f.extend_from_slice(&kind.to_le_bytes());
        f.extend_from_slice(&((v.len() / size) as u32).to_le_bytes());
        if v.len() > 4 {
            f.extend_from_slice(&at[i].to_le_bytes());
        } else {
            let mut four = v.clone();
            four.resize(4, 0);
            f.extend_from_slice(&four);
        }
    }
    f.extend_from_slice(&[0; 4]);
    let start = Instant::now();
    let img = phai_image::dng::render(&f, phai_image::MOST_PIXELS).unwrap();
    let s = start.elapsed().as_secs_f64();
    assert_eq!((img.width, img.height), (w as usize, h as usize));
    println!(
        "DNG {}x{}: {:.2} s, {:.1} million pixels a second",
        w,
        h,
        s,
        (w * h) as f64 / s / 1e6
    );
}
