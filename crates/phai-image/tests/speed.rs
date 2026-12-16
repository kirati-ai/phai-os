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
